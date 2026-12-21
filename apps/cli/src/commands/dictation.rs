use serde::Serialize;

use crate::cli::DictationCommand;
use crate::local_api::{LocalApi, QUICK_TIMEOUT};
use crate::{Error, Result, output, settings};
use anlg_agent_access::Pagination;

/// Sends a dictation command to the running app.
pub async fn control(api: &LocalApi, command: DictationCommand, json: bool) -> Result<()> {
    let (operation, path, print, mic) = match command {
        DictationCommand::Start { print, mic } => {
            ("dictation.start", "/v1/dictation/start", print, mic)
        }
        DictationCommand::Stop => ("dictation.stop", "/v1/dictation/stop", false, None),
        DictationCommand::Toggle => ("dictation.toggle", "/v1/dictation/toggle", false, None),
        DictationCommand::Cancel => ("dictation.cancel", "/v1/dictation/cancel", false, None),
        DictationCommand::Status => {
            let answer = api.get_json("/v1/dictation/status").await?;
            return emit(
                "dictation.status",
                &answer,
                json,
                describe(&answer["dictation"]),
            );
        }
        DictationCommand::History { .. } => unreachable!("history reads the database"),
    };
    // A printing dictation records until it is stopped, so it waits as long
    // as the app does.
    let mut body = serde_json::Map::new();
    if print {
        body.insert("print".into(), true.into());
    }
    if let Some(mic) = mic {
        body.insert("microphone".into(), mic.into());
    }
    let body = (!body.is_empty()).then_some(serde_json::Value::Object(body));
    let answer = if print {
        api.post_json(path, body, None).await?
    } else {
        api.post_json(path, body, Some(QUICK_TIMEOUT)).await?
    };
    let text = if print {
        answer["text"].as_str().unwrap_or_default().to_string()
    } else {
        let changed = answer["changed"].as_bool().unwrap_or(false);
        match (operation, changed) {
            ("dictation.start", true) => "Dictation started.".into(),
            ("dictation.start", false) => "A dictation is already recording.".into(),
            ("dictation.toggle", true) => describe(&answer["dictation"]),
            (_, false) => "No dictation is recording.".into(),
            ("dictation.cancel", true) => "Dictation cancelled.".into(),
            _ => "Dictation stopped.".into(),
        }
    };
    emit(operation, &answer, json, text)
}

fn emit(
    operation: &'static str,
    answer: &serde_json::Value,
    json: bool,
    text: String,
) -> Result<()> {
    if json {
        output::emit(&output::json(operation, answer, None)?);
    } else {
        output::emit(&text);
    }
    Ok(())
}

fn describe(state: &serde_json::Value) -> String {
    if !state["enabled"].as_bool().unwrap_or(false) {
        return "Dictation is off.".into();
    }
    let phase = state["phase"].as_str().unwrap_or("idle");
    let pending = state["pending"].as_u64().unwrap_or(0);
    let mut text = match phase {
        "idle" if pending == 0 => "Dictation is idle.".to_string(),
        "starting" => "Dictation is starting.".to_string(),
        "recording" => "Dictation is recording.".to_string(),
        _ => "Dictation is transcribing.".to_string(),
    };
    if pending > 0 {
        text.push_str(&format!(" {pending} waiting to be typed."));
    }
    if let Some(error) = state["error"].as_str() {
        text.push_str(&format!("\nLast error: {error}"));
    }
    text
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Dictation {
    id: String,
    created_at: String,
    duration_ms: i64,
    #[sqlx(rename = "target_app_name")]
    app: Option<String>,
    #[sqlx(rename = "target_app_id")]
    app_id: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    language: Option<String>,
    #[sqlx(rename = "final_text")]
    text: String,
    raw_text: String,
    inserted: bool,
}

/// How far back the app keeps dictations, as an SQLite date modifier;
/// `None` keeps them all.
fn retention_modifier(retention: Option<&str>) -> Option<&'static str> {
    match retention.unwrap_or("week") {
        "day" => Some("-1 days"),
        "month" => Some("-30 days"),
        "off" | "forever" => None,
        _ => Some("-7 days"),
    }
}

pub async fn history(
    db: &anlg_db_core::Db,
    query: Option<String>,
    app: Option<String>,
    limit: u32,
    offset: u32,
) -> Result<(Vec<Dictation>, Pagination)> {
    let mut connection = db
        .pool()
        .acquire()
        .await
        .map_err(|error| Error::operation("read dictation history", error.to_string()))?;
    let retention = settings::text(
        &mut connection,
        "dictation_history_retention",
        &["dictation", "history_retention"],
    )
    .await?;
    // Entries the app has not purged yet but would no longer show.
    let mut rows: Vec<Dictation> = sqlx::query_as(
        "SELECT id, created_at, duration_ms, target_app_name, target_app_id, provider,
                model, language, final_text, raw_text, inserted
         FROM dictation_history
         WHERE (?1 IS NULL OR created_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1))
           AND (?2 IS NULL OR instr(lower(raw_text || char(10) || final_text), lower(?2)) > 0)
           AND (?3 IS NULL OR instr(lower(coalesce(target_app_name, '') || char(10)
                || coalesce(target_app_id, '')), lower(?3)) > 0)
         ORDER BY created_at DESC, id DESC
         LIMIT ?4 OFFSET ?5",
    )
    .bind(retention_modifier(retention.as_deref()))
    .bind(query.filter(|query| !query.trim().is_empty()))
    .bind(app.filter(|app| !app.trim().is_empty()))
    .bind(i64::from(limit) + 1)
    .bind(i64::from(offset))
    .fetch_all(&mut *connection)
    .await
    .map_err(|error| Error::operation("read dictation history", error.to_string()))?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let pagination = Pagination {
        offset,
        limit,
        returned: rows.len(),
        total: None,
        next_offset: more.then(|| offset + limit),
    };
    Ok((rows, pagination))
}

pub fn render_history(dictations: &[Dictation]) -> String {
    if dictations.is_empty() {
        return "No dictations found.".into();
    }
    dictations
        .iter()
        .map(|dictation| {
            let when = dictation
                .created_at
                .get(..16)
                .unwrap_or(&dictation.created_at)
                .replace('T', " ");
            let app = dictation.app.as_deref().unwrap_or("-");
            let text = if dictation.text.trim().is_empty() {
                if dictation.raw_text.trim().is_empty() {
                    "(not transcribed)"
                } else {
                    dictation.raw_text.trim()
                }
            } else {
                dictation.text.trim()
            };
            format!("{when}  {app}  {text}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_api::tests::{mock_server, write_discovery};

    #[tokio::test]
    async fn history_lists_recent_dictations_newest_first_within_the_retention() {
        let dir = tempfile::tempdir().unwrap();
        let db = anlg_db_core::Db::connect_local_plain(&dir.path().join("app.db"))
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO dictation_history (id, created_at, target_app_name, raw_text, final_text, inserted) VALUES
             ('old', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 days'), 'Slack', 'old note', 'Old note.', 1),
             ('a', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 hours'), 'Slack', 'ship it', 'Ship it.', 1),
             ('b', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hours'), 'Mail', 'hello team', 'Hello, team.', 1)",
        )
        .execute(db.pool())
        .await
        .unwrap();

        let (all, pagination) = history(&db, None, None, 1, 0).await.unwrap();
        assert_eq!(all[0].id, "b");
        assert_eq!(pagination.next_offset, Some(1));
        let (rest, pagination) = history(&db, None, None, 20, 1).await.unwrap();
        assert_eq!(
            rest.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        assert_eq!(pagination.next_offset, None);

        let (found, _) = history(&db, Some("SHIP".into()), None, 20, 0)
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        let (mail, _) = history(&db, None, Some("mail".into()), 20, 0)
            .await
            .unwrap();
        assert_eq!(render_history(&mail).split("  ").nth(1), Some("Mail"));

        sqlx::query(
            "INSERT INTO app_settings (id, value_json) VALUES ('dictation_history_retention', '\"forever\"')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let (kept, _) = history(&db, None, None, 20, 0).await.unwrap();
        assert_eq!(kept.len(), 3);
    }

    #[tokio::test]
    async fn a_printing_start_prints_the_dictations_text() {
        let dir = tempfile::tempdir().unwrap();
        let (url, received) = mock_server(vec![(
            200,
            r#"{"changed":true,"dictation":{"enabled":true,"phase":"idle","pending":0},"text":"Hello, team.","raw_text":"hello team"}"#.into(),
        )])
        .await;
        let api = LocalApi::from_discovery(&write_discovery(dir.path(), &url, "llt_x")).unwrap();
        control(
            &api,
            DictationCommand::Start {
                print: true,
                mic: None,
            },
            false,
        )
        .await
        .unwrap();
        let (head, body) = &received.lock().unwrap()[0];
        assert!(head.starts_with("POST /v1/dictation/start "));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(body).unwrap(),
            serde_json::json!({ "print": true })
        );
    }
}
