use anlg_db_core::Db;
use sqlx::Row as _;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sheet {
    Meetings,
    Tasks,
    Dictations,
}

impl Sheet {
    pub fn name(self) -> &'static str {
        match self {
            Self::Meetings => "meetings",
            Self::Tasks => "tasks",
            Self::Dictations => "dictations",
        }
    }

    fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Meetings => &[
                "id",
                "title",
                "kind",
                "created_at",
                "started_at",
                "ended_at",
                "duration_minutes",
                "folder",
                "participants",
            ],
            Self::Tasks => &[
                "id",
                "text",
                "status",
                "due_at",
                "completed_at",
                "assignee",
                "meeting",
                "created_at",
            ],
            Self::Dictations => &[
                "id",
                "created_at",
                "duration_seconds",
                "app",
                "provider",
                "model",
                "language",
                "raw_text",
                "final_text",
            ],
        }
    }

    fn query(self) -> &'static str {
        match self {
            Self::Meetings => {
                "SELECT session.id, session.title, session.kind, session.created_at,
                   session.started_at, session.ended_at,
                   CASE WHEN session.started_at <> '' AND session.ended_at <> ''
                     THEN ROUND((julianday(session.ended_at) - julianday(session.started_at)) * 1440, 1)
                   END AS duration_minutes,
                   session.folder_path AS folder,
                   COALESCE((
                     SELECT group_concat(name, '; ') FROM (
                       SELECT COALESCE(NULLIF(human.name, ''), participant.display_name) AS name
                       FROM session_participants AS participant
                       LEFT JOIN humans AS human
                         ON human.id = participant.human_id AND human.deleted_at IS NULL
                       WHERE participant.session_id = session.id
                         AND participant.source <> 'excluded'
                         AND participant.deleted_at IS NULL
                       ORDER BY name)), '') AS participants
                 FROM sessions AS session
                 WHERE session.deleted_at IS NULL
                 ORDER BY session.created_at DESC"
            }
            Self::Tasks => {
                "SELECT item.id, item.text, item.status, item.due_at, item.completed_at,
                   COALESCE(human.name, '') AS assignee, COALESCE(session.title, '') AS meeting,
                   item.created_at
                 FROM action_items AS item
                 LEFT JOIN humans AS human
                   ON human.id = item.assignee_human_id AND human.deleted_at IS NULL
                 LEFT JOIN sessions AS session
                   ON session.id = item.session_id AND session.deleted_at IS NULL
                 WHERE item.deleted_at IS NULL
                 ORDER BY item.created_at DESC"
            }
            Self::Dictations => {
                "SELECT id, created_at, ROUND(duration_ms / 1000.0, 1) AS duration_seconds,
                   COALESCE(target_app_name, '') AS app, COALESCE(provider, '') AS provider,
                   COALESCE(model, '') AS model, COALESCE(language, '') AS language,
                   raw_text, final_text
                 FROM dictation_history
                 ORDER BY created_at DESC"
            }
        }
    }
}

/// Every meeting, task or dictation as a CSV file, newest first, and how many.
pub async fn spreadsheet(db: &Db, sheet: Sheet) -> anyhow::Result<(String, usize)> {
    let rows = sqlx::query(sheet.query()).fetch_all(db.pool()).await?;
    let columns = sheet.columns();
    let mut lines = vec![columns.join(",")];
    for row in &rows {
        let mut fields = Vec::with_capacity(columns.len());
        for column in columns {
            let text = match row.try_get::<Option<String>, _>(*column) {
                Ok(text) => text.unwrap_or_default(),
                Err(_) => row
                    .try_get::<Option<f64>, _>(*column)?
                    .map(|number| number.to_string())
                    .unwrap_or_default(),
            };
            fields.push(field(&text));
        }
        lines.push(fields.join(","));
    }
    lines.push(String::new());
    Ok((lines.join("\r\n"), rows.len()))
}

fn field(text: &str) -> String {
    // A leading =, +, - or @ would run as a formula in a spreadsheet app.
    let safe = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_owned()
    };
    if safe.contains(['"', ',', '\r', '\n']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, create_note};

    #[test]
    fn a_field_can_not_become_a_formula_nor_another_column() {
        assert_eq!(field("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(field("a, \"b\""), "\"a, \"\"b\"\"\"");
        assert_eq!(field("-1,5"), "\"'-1,5\"");
        assert_eq!(field("plain"), "plain");
    }

    #[test]
    fn every_sheet_is_read_from_the_database() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            sqlx::query(
                "UPDATE sessions SET title = 'Plan, B', started_at = '2026-01-01T10:00:00Z',
                   ended_at = '2026-01-01T10:30:00Z' WHERE id = ?",
            )
            .bind(&note)
            .execute(db.pool())
            .await
            .unwrap();
            let (text, count) = spreadsheet(&db, Sheet::Meetings).await.unwrap();
            assert_eq!(count, 1);
            assert!(text.contains("\"Plan, B\""), "{text}");
            assert!(text.contains(",30,"), "{text}");
            assert!(text.ends_with("\r\n"));
            for sheet in [Sheet::Tasks, Sheet::Dictations] {
                let (text, count) = spreadsheet(&db, sheet).await.unwrap();
                assert_eq!((text.lines().count(), count), (1, 0));
            }
        });
    }
}
