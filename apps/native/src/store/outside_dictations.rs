//! Dictations of other apps, added to the history without their audio.

use std::collections::HashSet;

use anlg_db_core::Db;
use anlg_dictation_engine::target_app::TargetApp;
use anlg_meeting_import::ImportedDictation;
use chrono::{DateTime, Utc};

use super::dictations::{Rules, WRITES, cutoff, iso};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blocked {
    Off,
    Privacy,
}

/// What importing would add, newest first, and why the others stay out.
#[derive(Clone, Debug, Default)]
pub struct DictationImport {
    pub found: usize,
    pub fresh: Vec<ImportedDictation>,
    pub already_here: usize,
    /// They would go again at once.
    pub too_old: usize,
    pub excluded: usize,
    pub over_limit: usize,
    pub blocked: Option<Blocked>,
}

fn app_of(entry: &ImportedDictation) -> Option<TargetApp> {
    let name = entry.app_name.clone()?;
    // The ids of a Mac, as Wispr Flow names apps there.
    let parts: Vec<_> = name.split('.').collect();
    let named = |part: &&str| {
        !part.is_empty()
            && part
                .chars()
                .all(|it| it.is_ascii_alphanumeric() || it == '_' || it == '-')
    };
    let is_id = parts.len() > 2 && parts.iter().all(|part| named(&part));
    Some(TargetApp {
        id: is_id.then(|| name.clone()),
        name,
    })
}

async fn plan(
    db: &Db,
    mut found: Vec<ImportedDictation>,
    now: DateTime<Utc>,
) -> anyhow::Result<DictationImport> {
    let rules = Rules::load(db).await?;
    let rows: Vec<(String, bool)> = sqlx::query_as("SELECT id, pinned FROM dictation_history")
        .fetch_all(db.pool())
        .await?;
    let kept = rows.iter().filter(|(_, pinned)| !pinned).count();
    let mut known: HashSet<String> = rows.into_iter().map(|(id, _)| id).collect();
    let oldest = cutoff(&rules.retention, now);
    let mut plan = DictationImport {
        found: found.len(),
        blocked: if rules.privacy {
            Some(Blocked::Privacy)
        } else {
            rules.off().then_some(Blocked::Off)
        },
        ..Default::default()
    };
    found.sort_by_key(|entry| std::cmp::Reverse(entry.created_at));
    for entry in found {
        let former = entry.former_id.as_ref();
        if known.contains(&entry.id) || former.is_some_and(|id| known.contains(id)) {
            plan.already_here += 1;
        } else if app_of(&entry).is_some_and(|app| rules.excludes(&app)) {
            plan.excluded += 1;
        } else if oldest
            .as_ref()
            .is_some_and(|oldest| written(&entry) < *oldest)
        {
            plan.too_old += 1;
        } else {
            known.insert(entry.id.clone());
            plan.fresh.push(entry);
        }
    }
    if let Ok(most) = usize::try_from(rules.most)
        && most > 0
    {
        // What is already here never makes room for what comes from outside.
        let room = most.saturating_sub(kept);
        plan.over_limit = plan.fresh.len().saturating_sub(room);
        plan.fresh.truncate(room);
    }
    Ok(plan)
}

fn written(entry: &ImportedDictation) -> String {
    iso(DateTime::from_timestamp_millis(entry.created_at).unwrap_or_default())
}

/// What importing these would add, before anything is written.
pub async fn preview_dictation_import(
    db: &Db,
    found: Vec<ImportedDictation>,
) -> anyhow::Result<DictationImport> {
    plan(db, found, Utc::now()).await
}

/// Adds the ones that the history has room for, all or none. Says how many.
pub async fn import_dictations(
    db: &Db,
    found: Vec<ImportedDictation>,
    source: &str,
) -> anyhow::Result<usize> {
    let _turn = WRITES.lock().await;
    let plan = plan(db, found, Utc::now()).await?;
    if plan.blocked.is_some() {
        return Ok(0);
    }
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    for entry in &plan.fresh {
        let app = app_of(entry);
        // `model` tells the app that wrote it down.
        sqlx::query(
            "INSERT OR IGNORE INTO dictation_history (
               id, created_at, target_app_name, target_app_id, model, language,
               raw_text, final_text, inserted
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1)",
        )
        .bind(&entry.id)
        .bind(written(entry))
        .bind(app.as_ref().map(|app| &app.name))
        .bind(app.as_ref().and_then(|app| app.id.as_ref()))
        .bind(source)
        .bind(&entry.language)
        .bind(&entry.raw_text)
        .bind(&entry.final_text)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(plan.fresh.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, set_setting};

    fn dictation(id: &str, days_ago: i64, app: Option<&str>) -> ImportedDictation {
        ImportedDictation {
            id: id.into(),
            former_id: None,
            created_at: (Utc::now() - chrono::Duration::days(days_ago)).timestamp_millis(),
            raw_text: format!("um {id}"),
            final_text: id.into(),
            app_name: app.map(str::to_owned),
            language: None,
        }
    }

    #[test]
    fn only_what_the_history_would_keep_comes_in_once() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store
            .block_on(|db| async move {
                let excluded = r#"["com.agilebits.onepassword"]"#;
                set_setting(&db, "dictation_history_excluded_apps", excluded.into()).await?;
                set_setting(&db, "dictation_history_max_count", 3.into()).await?;
                let found = vec![
                    dictation("old", 30, None),
                    dictation("b", 2, Some("com.tinyspeck.slackmacgap")),
                    dictation("a", 1, None),
                    dictation("secret", 1, Some("com.agilebits.onepassword")),
                ];
                let plan = preview_dictation_import(&db, found.clone()).await?;
                let fresh: Vec<_> = plan.fresh.iter().map(|entry| &*entry.id).collect();
                assert_eq!(fresh, ["a", "b"]);
                assert_eq!((plan.found, plan.too_old, plan.excluded), (4, 1, 1));
                assert_eq!(import_dictations(&db, found, "Wispr Flow").await?, 2);

                let mut again = dictation("new id", 1, None);
                again.former_id = Some("a".into());
                let more = vec![again, dictation("c", 1, None), dictation("d", 2, None)];
                let plan = preview_dictation_import(&db, more).await?;
                assert_eq!((plan.already_here, plan.over_limit), (1, 1));
                assert_eq!(plan.fresh[0].id, "c");

                let slack: (String, String, String, String) = sqlx::query_as(
                    "SELECT target_app_id, model, raw_text, final_text
                     FROM dictation_history WHERE id = 'b'",
                )
                .fetch_one(db.pool())
                .await?;
                assert_eq!(slack.0, "com.tinyspeck.slackmacgap");
                assert_eq!(
                    (&*slack.1, &*slack.2, &*slack.3),
                    ("Wispr Flow", "um b", "b")
                );

                set_setting(&db, "privacy_mode", true.into()).await?;
                let blocked = vec![dictation("e", 0, None)];
                assert_eq!(import_dictations(&db, blocked, "Handy").await?, 0);
                anyhow::Ok(())
            })
            .unwrap();
    }
}
