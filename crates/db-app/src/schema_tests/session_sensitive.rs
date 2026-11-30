use super::*;

const MIGRATION: &str = "20261130120500_session_sensitive";

#[tokio::test]
async fn session_sensitive_migration_leaves_existing_meetings_visible_and_older_builds_open_it() {
    let db = Db::connect_memory_plain().await.unwrap();
    let older = anlg_db_migrate::DbSchema {
        steps: migration_steps_before(MIGRATION),
    };
    anlg_db_migrate::migrate(&db, older).await.unwrap();
    sqlx::query("INSERT INTO sessions (id, title) VALUES ('session-1', 'Kept')")
        .execute(db.pool())
        .await
        .unwrap();

    anlg_db_migrate::migrate(&db, schema()).await.unwrap();
    let session = crate::get_session(db.pool(), "session-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.sensitive, 0);

    anlg_db_migrate::migrate(&db, older).await.unwrap();
}
