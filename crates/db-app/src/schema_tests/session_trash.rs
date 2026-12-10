use super::*;

const MIGRATION: &str = "20261209120000_session_trash";

#[tokio::test]
async fn session_trash_migration_keeps_earlier_deletions_out_of_the_trash_and_older_builds_open_it()
{
    let db = Db::connect_memory_plain().await.unwrap();
    let older = anlg_db_migrate::DbSchema {
        steps: migration_steps_before(MIGRATION),
    };
    anlg_db_migrate::migrate(&db, older).await.unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, title, deleted_at) VALUES
           ('kept', 'Kept', NULL),
           ('deleted', 'Deleted', '2026-01-01T00:00:00.000Z')",
    )
    .execute(db.pool())
    .await
    .unwrap();

    anlg_db_migrate::migrate(&db, schema()).await.unwrap();
    assert!(
        crate::get_session(db.pool(), "kept")
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        crate::list_trashed_sessions(db.pool())
            .await
            .unwrap()
            .is_empty()
    );

    anlg_db_migrate::migrate(&db, older).await.unwrap();
}
