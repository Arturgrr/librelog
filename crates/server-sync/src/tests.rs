use super::*;

async fn app_db() -> anlg_db_core::Db {
    let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
    anlg_db_app::prepare_schema(&db).await.unwrap();
    db
}

async fn write_session(pool: &SqlitePool, id: &str, title: &str) {
    sqlx::query(
        "INSERT INTO sessions (id, title, folder_path, workspace_id)
         VALUES (?, ?, 'work', (SELECT json_extract(value_json, '$.workspace_id') FROM app_settings WHERE id = 'cloudsync_workspace_binding'))
         ON CONFLICT (id) DO UPDATE SET title = excluded.title",
    )
    .bind(id)
    .bind(title)
    .execute(pool)
    .await
    .unwrap();
}

async fn sessions(pool: &SqlitePool) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT id, title, workspace_id FROM sessions ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn relay(from: &SqlitePool, to: &SqlitePool) -> ApplyReport {
    let pending = pending(from, 100).await.unwrap();
    let rows: Vec<IncomingRow> = pending
        .iter()
        .map(|row| open_change(&to_plain_change(row, 1), "space", None).unwrap())
        .collect();
    acknowledge(from, &pending).await.unwrap();
    apply(to, &rows, Waiting::Keep).await.unwrap()
}

#[tokio::test]
async fn a_row_written_on_one_device_lands_on_the_other_in_its_workspace() {
    let a = app_db().await;
    let b = app_db().await;
    write_session(a.pool(), "s1", "Planning").await;

    let report = relay(a.pool(), b.pool()).await;
    assert_eq!(report.applied, 1);

    let b_workspace = local_workspace_id(b.pool()).await.unwrap();
    assert_eq!(
        sessions(b.pool()).await,
        vec![("s1".into(), "Planning".into(), b_workspace)]
    );
    // What a pull wrote is not pushed back.
    assert!(pending(b.pool(), 100).await.unwrap().is_empty());
    assert!(pending(a.pool(), 100).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_delete_travels_and_an_unpushed_local_edit_wins() {
    let a = app_db().await;
    let b = app_db().await;
    write_session(a.pool(), "s1", "One").await;
    write_session(a.pool(), "s2", "Two").await;
    relay(a.pool(), b.pool()).await;

    sqlx::query("DELETE FROM sessions WHERE id = 's1'")
        .execute(a.pool())
        .await
        .unwrap();
    write_session(a.pool(), "s2", "Two from A").await;
    write_session(b.pool(), "s2", "Two from B").await;

    let report = relay(a.pool(), b.pool()).await;
    assert_eq!(report.applied, 1);
    assert_eq!(report.kept_local, 1);
    let titles: Vec<String> = sessions(b.pool()).await.into_iter().map(|s| s.1).collect();
    assert_eq!(titles, vec!["Two from B".to_string()]);
}

#[tokio::test]
async fn a_row_rewritten_after_its_push_stays_pending() {
    let a = app_db().await;
    write_session(a.pool(), "s1", "First").await;
    let first = pending(a.pool(), 100).await.unwrap();
    write_session(a.pool(), "s1", "Second").await;
    acknowledge(a.pool(), &first).await.unwrap();
    let left = pending(a.pool(), 100).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].row.as_ref().unwrap()["title"], "Second");
}

#[tokio::test]
async fn a_sealed_change_hides_the_row_and_opens_with_the_space_key() {
    let a = app_db().await;
    write_session(a.pool(), "session-in-the-clear", "Secret plans").await;
    let row = pending(a.pool(), 100).await.unwrap().remove(0);
    let key = anlg_e2ee::WorkspaceKey::generate().unwrap();
    let writer = writer_id("3f1c2a9e-0000-4000-8000-00000000abcd");

    let change = to_sealed_change(&key, "space", &writer, 1, &row, 5).unwrap();
    assert!(change.table.is_none());
    assert!(!change.payload.contains("Secret plans"));
    assert!(!change.record_id.contains("session-in-the-clear"));

    let opened = open_change(&change, "space", Some(&key)).unwrap();
    assert_eq!(opened.table, "sessions");
    assert_eq!(opened.row.unwrap()["title"], "Secret plans");

    let other = anlg_e2ee::WorkspaceKey::generate().unwrap();
    assert!(open_change(&change, "space", Some(&other)).is_err());
    assert!(open_change(&change, "other-space", Some(&key)).is_err());
}

#[test]
fn writer_ids_are_32_hex_characters() {
    let id = writer_id("3F1C2A9E-0000-4000-8000-00000000ABCD");
    assert_eq!(id.len(), 32);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    );
    assert_eq!(writer_id("ab").len(), 32);
}

#[tokio::test]
async fn a_new_space_gets_the_whole_library_and_the_newest_version_wins() {
    let a = app_db().await;
    let b = app_db().await;
    for (db, updated) in [
        (&a, "2026-12-20T10:00:00.000Z"),
        (&b, "2026-12-21T10:00:00.000Z"),
    ] {
        write_session(db.pool(), "s1", updated).await;
        sqlx::query("UPDATE sessions SET updated_at = ? WHERE id = 's1'")
            .bind(updated)
            .execute(db.pool())
            .await
            .unwrap();
    }
    let pushed = pending(b.pool(), 100).await.unwrap();
    acknowledge(b.pool(), &pushed).await.unwrap();
    assert!(pending(b.pool(), 100).await.unwrap().is_empty());
    queue_everything(b.pool()).await.unwrap();
    let again = pending(b.pool(), 100).await.unwrap();
    assert!(again.iter().any(|row| row.row_id == "s1"));

    let incoming: Vec<IncomingRow> = again
        .iter()
        .filter(|row| row.table == "sessions")
        .map(|row| open_change(&to_plain_change(row, 1), "space", None).unwrap())
        .collect();
    let report = apply(a.pool(), &incoming, Waiting::Newest).await.unwrap();
    assert_eq!(report.applied, 1);
    assert_eq!(sessions(a.pool()).await[0].1, "2026-12-21T10:00:00.000Z");
    assert!(
        !pending(a.pool(), 100)
            .await
            .unwrap()
            .iter()
            .any(|row| row.row_id == "s1")
    );

    // Every synced table can be compared.
    for table in SYNCED_TABLES {
        let row = IncomingRow {
            table: table.to_string(),
            row_id: "none".into(),
            row: Some(serde_json::Map::from_iter([(
                "updated_at".to_string(),
                "2026".into(),
            )])),
        };
        let mut conn = a.pool().acquire().await.unwrap();
        assert!(!is_newer(&mut conn, &row, "w").await.unwrap(), "{table}");
    }
}

#[tokio::test]
async fn a_pull_waits_for_another_writer() {
    let source = app_db().await;
    write_session(source.pool(), "s1", "Synced").await;
    let rows: Vec<IncomingRow> = pending(source.pool(), 100)
        .await
        .unwrap()
        .iter()
        .map(|row| open_change(&to_plain_change(row, 1), "space", None).unwrap())
        .collect();

    let dir = tempfile::tempdir().unwrap();
    let db = anlg_db_core::Db::connect_local_plain(dir.path().join("app.db"))
        .await
        .unwrap();
    anlg_db_app::prepare_schema(&db).await.unwrap();
    let mut other = db.pool().begin_with("BEGIN IMMEDIATE").await.unwrap();
    let pool = db.pool().clone();
    let pull = tokio::spawn(async move { apply(&pool, &rows, Waiting::Keep).await });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    sqlx::query("INSERT INTO app_settings (id, value_json) VALUES ('other', '1')")
        .execute(&mut *other)
        .await
        .unwrap();
    other.commit().await.unwrap();

    pull.await.unwrap().unwrap();
    assert_eq!(sessions(db.pool()).await[0].1, "Synced");
}
