use anlg_db_core::Db;
use anlg_fs_sync_core::{FsSyncCore, session::delete_session_dir};
use anlg_note_library::deletion::{
    TombstoneSessionRequest, TrashedSessionRequest, list_expired_trashed_sessions,
    list_trashed_sessions, purge_trashed_session, restore_trashed_session, soft_delete_session,
};
use chrono::{DateTime, Local, Utc};

use super::now;

const KEPT_DAYS: i64 = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct TrashedNote {
    pub id: String,
    pub title: String,
    pub deleted_at: Option<DateTime<Local>>,
}

impl TrashedNote {
    /// How many days it stays, today included.
    pub fn days_left(&self, now: DateTime<Utc>) -> i64 {
        let Some(deleted_at) = self.deleted_at else {
            return KEPT_DAYS;
        };
        let day = 24 * 60 * 60 * 1000;
        let left = KEPT_DAYS * day - (now - deleted_at.with_timezone(&Utc)).num_milliseconds();
        (left.max(0) + day - 1) / day
    }
}

pub(super) async fn list(db: &Db) -> anyhow::Result<Vec<TrashedNote>> {
    let notes = list_trashed_sessions(db.pool())
        .await
        .map_err(anyhow::Error::msg)?;
    Ok(notes
        .into_iter()
        .map(|note| TrashedNote {
            id: note.id,
            title: note.title,
            deleted_at: DateTime::parse_from_rfc3339(&note.deleted_at)
                .ok()
                .map(|date| date.with_timezone(&Local)),
        })
        .collect())
}

pub async fn trash_note(db: &Db, id: &str) -> anyhow::Result<()> {
    let request = TombstoneSessionRequest {
        session_id: id.to_owned(),
        tombstone: now(),
    };
    soft_delete_session(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

pub async fn restore_note(db: &Db, id: &str) -> anyhow::Result<()> {
    let request = TrashedSessionRequest {
        session_id: id.to_owned(),
    };
    restore_trashed_session(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

/// Deletes a note in the Trash for good: its files first, so that a failure
/// leaves it there to try again.
pub async fn delete_forever(db: &Db, files: &FsSyncCore, id: &str) -> anyhow::Result<()> {
    let restored: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sessions WHERE id = ? AND deleted_at IS NULL")
            .bind(id)
            .fetch_optional(db.pool())
            .await?;
    if restored.is_some() {
        return Ok(());
    }
    // A note whose id is not a UUID never had a folder on disk.
    if uuid::Uuid::try_parse(id).is_ok() {
        delete_session_dir(&files.resolve_session_dir(id)?)?;
    }
    let request = TrashedSessionRequest {
        session_id: id.to_owned(),
    };
    purge_trashed_session(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

/// Deletes every note in the Trash, going on after one that fails.
pub async fn empty_trash(db: &Db, files: &FsSyncCore) -> anyhow::Result<()> {
    let ids = list(db).await?.into_iter().map(|note| note.id).collect();
    delete_all(db, files, ids).await
}

/// Deletes the notes whose days in the Trash are over.
pub async fn purge_expired(db: &Db, files: &FsSyncCore) -> anyhow::Result<()> {
    let ids = list_expired_trashed_sessions(db.pool())
        .await
        .map_err(anyhow::Error::msg)?;
    delete_all(db, files, ids).await
}

async fn delete_all(db: &Db, files: &FsSyncCore, ids: Vec<String>) -> anyhow::Result<()> {
    let mut outcome = Ok(());
    for id in ids {
        if let Err(error) = delete_forever(db, files, &id).await {
            tracing::error!(%error, "could not delete a note in the Trash");
            outcome = Err(error);
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::store::{Store, create_note, load};

    #[test]
    fn a_deleted_note_comes_back_or_goes_with_its_files() {
        let profile = tempfile::tempdir().unwrap();
        let store = Store::open(profile.path()).unwrap();
        let files = store.files();
        store.block_on(|db| async move {
            let id = create_note(&db, "work").await.unwrap();
            let folder = profile.path().join("sessions/work").join(&id);
            std::fs::create_dir_all(&folder).unwrap();
            trash_note(&db, &id).await.unwrap();
            let contents = load(&db).await.unwrap();
            assert!(contents.notes.is_empty());
            assert_eq!(contents.trash[0].id, id);
            assert_eq!(contents.trash[0].days_left(Utc::now()), 30);

            restore_note(&db, &id).await.unwrap();
            // Restored since the list was drawn: it keeps everything.
            delete_forever(&db, &files, &id).await.unwrap();
            assert_eq!(load(&db).await.unwrap().notes[0].folders, ["work"]);
            assert!(folder.is_dir());

            trash_note(&db, &id).await.unwrap();
            purge_expired(&db, &files).await.unwrap();
            assert_eq!(load(&db).await.unwrap().trash.len(), 1);
            empty_trash(&db, &files).await.unwrap();
            let contents = load(&db).await.unwrap();
            assert!(contents.trash.is_empty() && contents.notes.is_empty());
            assert!(!folder.exists());
        });
    }

    #[test]
    fn the_last_day_counts_until_it_ends() {
        let now = Utc::now();
        let left = |deleted: Option<Duration>| {
            TrashedNote {
                id: String::new(),
                title: String::new(),
                deleted_at: deleted.map(|ago| (now - ago).with_timezone(&Local)),
            }
            .days_left(now)
        };
        assert_eq!(left(Some(Duration::hours(1))), 30);
        assert_eq!(left(Some(Duration::days(29) + Duration::hours(1))), 1);
        assert_eq!(left(Some(Duration::days(31))), 0);
        assert_eq!(left(None), 30);
    }
}
