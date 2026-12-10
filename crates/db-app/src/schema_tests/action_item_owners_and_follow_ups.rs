use super::*;

const MIGRATION: &str = "20261210120000_action_item_owners_and_follow_ups";

#[tokio::test]
async fn action_item_owner_and_follow_up_migration_keeps_existing_rows_and_older_builds_open_it() {
    let db = Db::connect_memory_plain().await.unwrap();
    let older = anlg_db_migrate::DbSchema {
        steps: migration_steps_before(MIGRATION),
    };
    anlg_db_migrate::migrate(&db, older).await.unwrap();
    sqlx::query("INSERT INTO sessions (id, title) VALUES ('session-1', 'Kept')")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO action_items (id, session_id, text) VALUES ('item-1', 'session-1', 'Send the deck')",
    )
    .execute(db.pool())
    .await
    .unwrap();

    anlg_db_migrate::migrate(&db, schema()).await.unwrap();
    let (follow_up_of,): (String,) =
        sqlx::query_as("SELECT follow_up_of FROM sessions WHERE id = 'session-1'")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(follow_up_of, "");
    let (assignee_name, source_ms): (String, Option<i64>) =
        sqlx::query_as("SELECT assignee_name, source_ms FROM action_items WHERE id = 'item-1'")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!((assignee_name.as_str(), source_ms), ("", None));

    sqlx::query(
        "INSERT INTO sessions (id, title, follow_up_of) VALUES ('session-2', 'Next', 'session-1')",
    )
    .execute(db.pool())
    .await
    .unwrap();
    anlg_db_migrate::migrate(&db, older).await.unwrap();
    assert!(
        crate::get_session(db.pool(), "session-2")
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn fresh_schema_stores_action_item_owners_and_follow_ups() {
    let db = test_db().await;
    sqlx::query("INSERT INTO sessions (id, follow_up_of) VALUES ('session-1', 'session-0')")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO action_items (id, session_id, assignee_name, source_ms)
         VALUES ('item-1', 'session-1', 'Ana', 61000)",
    )
    .execute(db.pool())
    .await
    .unwrap();
}
