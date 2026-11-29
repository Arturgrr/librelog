use super::*;

const MIGRATION: &str = "20261128120000_session_chapters";

#[tokio::test]
async fn session_chapters_migration_keeps_existing_sessions_without_chapters_and_older_builds_open_it()
 {
    let db = Db::connect_memory_plain().await.unwrap();
    let older = anlg_db_migrate::DbSchema {
        steps: migration_steps_before(MIGRATION),
    };
    anlg_db_migrate::migrate(&db, older).await.unwrap();
    sqlx::query("INSERT INTO sessions (id, title) VALUES ('session-1', 'Kept')")
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(
        crate::get_session_chapters_json(db.pool(), "session-1")
            .await
            .unwrap(),
        ""
    );

    anlg_db_migrate::migrate(&db, schema()).await.unwrap();
    assert_eq!(
        crate::get_session_chapters_json(db.pool(), "session-1")
            .await
            .unwrap(),
        ""
    );

    let chapters =
        r#"{"refined":true,"chapters":[{"title":"Budget","summary":"Costs.","start_ms":0}]}"#;
    sqlx::query("UPDATE sessions SET chapters_json = ? WHERE id = 'session-1'")
        .bind(chapters)
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(
        crate::get_session_chapters_json(db.pool(), "session-1")
            .await
            .unwrap(),
        chapters
    );

    anlg_db_migrate::migrate(&db, older).await.unwrap();
}
