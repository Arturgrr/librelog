use super::*;

const MIGRATION: &str = "20261209130000_semantic_index";

#[tokio::test]
async fn semantic_index_migration_starts_empty_and_older_builds_open_it() {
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
    let chunks: i64 = sqlx::query_scalar("SELECT count(*) FROM semantic_chunks")
        .fetch_one(db.pool())
        .await
        .unwrap();
    let indexed: i64 = sqlx::query_scalar("SELECT count(*) FROM semantic_index_state")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!((chunks, indexed), (0, 0));

    anlg_db_migrate::migrate(&db, older).await.unwrap();
}
