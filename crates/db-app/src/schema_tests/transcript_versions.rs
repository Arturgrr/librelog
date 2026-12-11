use super::*;

const MIGRATION: &str = "20261214120000_transcript_versions";

#[tokio::test]
async fn transcript_versions_keep_the_newest_twenty_per_note_and_older_builds_open_the_database() {
    let db = Db::connect_memory_plain().await.unwrap();
    let older = anlg_db_migrate::DbSchema {
        steps: migration_steps_before(MIGRATION),
    };
    anlg_db_migrate::migrate(&db, older).await.unwrap();
    anlg_db_migrate::migrate(&db, schema()).await.unwrap();

    let mut conn = db.pool().acquire().await.unwrap();
    for index in 0..21 {
        crate::insert_transcript_version(
            &mut conn,
            &crate::TranscriptVersionInsert {
                session_id: "session-1".into(),
                reason: "retranscribed".into(),
                provider: String::new(),
                model: format!("model-{index}"),
                transcripts_json: "[]".into(),
            },
        )
        .await
        .unwrap();
    }
    let models: Vec<String> = sqlx::query_scalar(
        "SELECT model FROM transcript_versions WHERE session_id = 'session-1' ORDER BY rowid",
    )
    .fetch_all(&mut *conn)
    .await
    .unwrap();
    assert_eq!(models.len(), 20);
    assert_eq!(models.first().map(String::as_str), Some("model-1"));
    drop(conn);

    anlg_db_migrate::migrate(&db, older).await.unwrap();
}
