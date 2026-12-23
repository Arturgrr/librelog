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
            mine: false,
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

mod teams_and_personal {
    use super::*;
    use crate::teams;

    fn acme(root: &str, user: &str) -> Team {
        Team {
            space_id: "space-acme".into(),
            root_folder: root.into(),
            user_id: user.into(),
            user_name: format!("Name of {user}"),
        }
    }

    async fn run(pool: &SqlitePool, sql: &str) {
        for statement in sql.split(";\n").filter(|s| !s.trim().is_empty()) {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(pool)
                .await
                .unwrap_or_else(|error| panic!("{statement}: {error}"));
        }
    }

    /// A note with one row in every table that hangs from it.
    async fn note(pool: &SqlitePool, id: &str, folder: &str) {
        let ws = local_workspace_id(pool).await.unwrap();
        run(
            pool,
            &format!(
                "INSERT INTO sessions (id, workspace_id, owner_user_id, title, folder_path) VALUES ('{id}', '{ws}', '{ws}', 'secret of {id}', '{folder}');
INSERT INTO session_documents (id, workspace_id, session_id, body) VALUES ('doc-{id}', '{ws}', '{id}', 'body');
INSERT INTO transcripts (id, workspace_id, session_id, owner_user_id) VALUES ('tr-{id}', '{ws}', '{id}', '{ws}');
INSERT INTO session_participants (id, workspace_id, session_id, human_id) VALUES ('p-{id}', '{ws}', '{id}', '{ws}');
INSERT INTO session_attachments (id, workspace_id, session_id) VALUES ('att-{id}', '{ws}', '{id}');
INSERT OR IGNORE INTO tags (id, workspace_id, name) VALUES ('tag-{id}', '{ws}', 'tag-{id}');
INSERT INTO session_tags (id, workspace_id, session_id, tag_id) VALUES ('st-{id}', '{ws}', '{id}', 'tag-{id}');
INSERT INTO action_items (id, workspace_id, session_id, text) VALUES ('task-{id}', '{ws}', '{id}', 'do it')"
            ),
        )
        .await;
    }

    async fn personal_rows(pool: &SqlitePool) {
        let ws = local_workspace_id(pool).await.unwrap();
        run(
            pool,
            &format!(
                "INSERT INTO humans (id, workspace_id, name, memo) VALUES ('friend', '{ws}', 'Friend', 'private memo');
INSERT INTO organizations (id, workspace_id, name) VALUES ('org', '{ws}', 'Org');
INSERT INTO daily_notes (id, workspace_id, note_date, body) VALUES ('day', '{ws}', '2026-12-22', 'diary');
INSERT INTO synced_preferences (id, workspace_id, value_json) VALUES ('pref', '{ws}', '1');
INSERT INTO folders (id, workspace_id, path) VALUES ('f-home', '{ws}', 'Home');
INSERT INTO action_items (id, workspace_id, text) VALUES ('loose', '{ws}', 'buy bread')"
            ),
        )
        .await;
    }

    fn keys(rows: &[OutgoingRow]) -> std::collections::BTreeSet<String> {
        rows.iter()
            .map(|r| format!("{}/{}", r.table, r.row_id))
            .collect()
    }

    async fn send(
        from: &SqlitePool,
        team: &Team,
        to: &SqlitePool,
        at: &Team,
        mine: bool,
    ) -> ApplyReport {
        let rows = teams::pending(from, &Scope::Team(team.clone()), 1000)
            .await
            .unwrap();
        let incoming: Vec<IncomingRow> = rows
            .iter()
            .map(|row| IncomingRow {
                mine,
                ..open_change(&to_plain_change(row, 1), "space-acme", None).unwrap()
            })
            .collect();
        teams::sent(from, team, &rows).await.unwrap();
        acknowledge(from, &rows).await.unwrap();
        apply_in(to, &Scope::Team(at.clone()), &incoming, Waiting::Keep)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn nothing_personal_is_ever_queued_for_a_team() {
        let db = app_db().await;
        let pool = db.pool();
        personal_rows(pool).await;
        note(pool, "mine", "Home").await;
        let root = teams::join(pool, "space-acme", "c1", "Acme").await.unwrap();
        assert_eq!(root, "Acme");
        let team = acme(&root, "ana");
        note(pool, "theirs", "Acme/Sales").await;
        note(pool, "loose-note", "").await;
        teams::release(pool, "theirs").await.unwrap();

        let out = teams::pending(pool, &Scope::Team(team.clone()), 1000)
            .await
            .unwrap();
        let expected: std::collections::BTreeSet<String> = [
            "sessions/theirs",
            "session_documents/doc-theirs",
            "transcripts/tr-theirs",
            "session_participants/p-theirs",
            "session_attachments/att-theirs",
            "session_tags/st-theirs",
            "action_items/task-theirs",
            "tags/tag-theirs",
        ]
        .map(String::from)
        .into();
        assert_eq!(keys(&out), expected);

        // The personal queue has the rest, and not one row of the team.
        let personal = keys(&pending(pool, 1000).await.unwrap());
        assert!(personal.contains("sessions/mine") && personal.contains("daily_notes/day"));
        let shared: Vec<_> = personal
            .iter()
            .filter(|key| key.contains("theirs") && !key.starts_with("tags/"))
            .collect();
        assert!(shared.is_empty(), "{shared:?}");

        // A table added to the sync later is personal until someone says otherwise.
        for table in SYNCED_TABLES {
            let handled = ["sessions", "folders", "tags"].contains(table)
                || teams::NOTE_TABLES.contains(table);
            let personal = [
                "humans",
                "organizations",
                "daily_notes",
                "synced_preferences",
            ]
            .contains(table);
            assert!(handled != personal, "{table}");
        }
    }

    #[tokio::test]
    async fn a_note_waits_until_it_is_released() {
        let db = app_db().await;
        let pool = db.pool();
        let root = teams::join(pool, "space-acme", "c1", "Acme").await.unwrap();
        let scope = Scope::Team(acme(&root, "ana"));
        note(pool, "call", "Acme").await;
        assert!(teams::pending(pool, &scope, 1000).await.unwrap().is_empty());
        assert!(!keys(&pending(pool, 1000).await.unwrap()).contains("sessions/call"));

        // Until then the person may still take it back, whole.
        assert!(teams::take_back(pool, "call").await.unwrap());
        assert!(teams::pending(pool, &scope, 1000).await.unwrap().is_empty());
        assert!(keys(&pending(pool, 1000).await.unwrap()).contains("transcripts/tr-call"));

        teams::give(pool, "call", "space-acme", "").await.unwrap();
        teams::release(pool, "call").await.unwrap();
        assert!(!teams::take_back(pool, "call").await.unwrap());
        assert_eq!(teams::pending(pool, &scope, 1000).await.unwrap().len(), 8);
        teams::hold(pool, "call").await.unwrap();
        assert!(teams::pending(pool, &scope, 1000).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_change_of_folder_carries_a_note_across() {
        let db = app_db().await;
        let pool = db.pool();
        note(pool, "mine", "Home").await;
        teams::join(pool, "space-acme", "c1", "Acme").await.unwrap();
        note(pool, "theirs", "Acme").await;
        for sql in [
            "UPDATE sessions SET folder_path = 'Acme' WHERE id = 'mine'",
            "UPDATE sessions SET folder_path = 'Acme/Sales' WHERE id = 'mine'",
            "UPDATE sessions SET folder_path = 'Home' WHERE id = 'theirs'",
            "UPDATE folders SET deleted_at = 'now' WHERE path = 'Acme'",
        ] {
            assert!(sqlx::query(sql).execute(pool).await.is_err(), "{sql}");
        }
        run(
            pool,
            "UPDATE sessions SET folder_path = 'Acme/Sales' WHERE id = 'theirs';
UPDATE sessions SET folder_path = 'Acmeville' WHERE id = 'mine';
UPDATE folders SET path = 'Acme Inc' WHERE path = 'Acme';
UPDATE sessions SET folder_path = 'Acme Inc/Sales' WHERE id = 'theirs';
UPDATE sessions SET folder_path = '' WHERE id = 'theirs'",
        )
        .await;
        let folder: String =
            sqlx::query_scalar("SELECT folder_path FROM sessions WHERE id = 'theirs'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(folder, "Acme Inc");
        let root: String = sqlx::query_scalar("SELECT root_folder FROM team_spaces")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(root, "Acme Inc");
    }

    #[tokio::test]
    async fn colleagues_see_the_note_and_who_was_there() {
        let a = app_db().await;
        let b = app_db().await;
        let (a, b) = (a.pool(), b.pool());
        let root = teams::join(a, "space-acme", "c1", "Acme").await.unwrap();
        let ana = acme(&root, "ana");
        // Bia already has a personal folder called Acme: it stays personal.
        note(b, "bia-own", "acme").await;
        let root = teams::join(b, "space-acme", "c9", "Acme").await.unwrap();
        assert_eq!(root, "Acme 2");
        let bia = acme(&root, "bia");

        note(a, "call", "Acme/Sales").await;
        let ws = local_workspace_id(a).await.unwrap();
        run(
            a,
            &format!("INSERT INTO humans (id, workspace_id, name, email, memo) VALUES ('client', '{ws}', 'Client', 'c@x.com', 'private memo');
INSERT INTO session_participants (id, workspace_id, session_id, human_id) VALUES ('p2', '{ws}', 'call', 'client')"),
        )
        .await;
        teams::release(a, "call").await.unwrap();
        let sent = teams::pending(a, &Scope::Team(ana.clone()), 1000)
            .await
            .unwrap();
        let wire = format!("{sent:?}");
        assert!(
            !wire.contains("private memo") && !wire.contains(&ws),
            "{wire}"
        );
        let report = send(a, &ana, b, &bia, false).await;
        assert_eq!((report.refused, report.failed.len()), (0, 0), "{report:?}");

        let (title, folder): (String, String) =
            sqlx::query_as("SELECT title, folder_path FROM sessions WHERE id = 'call'")
                .fetch_one(b)
                .await
                .unwrap();
        assert_eq!(
            (title.as_str(), folder.as_str()),
            ("secret of call", "Acme 2/Sales")
        );
        let people: Vec<(String, String)> = sqlx::query_as(
            "SELECT h.name, h.memo FROM session_participants p JOIN humans h ON h.id = p.human_id
             WHERE p.session_id = 'call' ORDER BY h.name",
        )
        .fetch_all(b)
        .await
        .unwrap();
        assert_eq!(
            people,
            vec![
                ("Client".into(), String::new()),
                ("Name of ana".into(), String::new())
            ]
        );
        // What arrived is not sent again, and never to Bia's personal space.
        assert!(
            teams::pending(b, &Scope::Team(bia.clone()), 1000)
                .await
                .unwrap()
                .is_empty()
        );
        let personal = keys(&pending(b, 1000).await.unwrap());
        assert!(
            !personal
                .iter()
                .any(|k| k.contains("call") || k.contains("client")),
            "{personal:?}"
        );

        // Bia deletes a task of the note: it goes to the team only.
        run(b, "DELETE FROM action_items WHERE id = 'task-call'").await;
        assert!(!keys(&pending(b, 1000).await.unwrap()).contains("action_items/task-call"));
        assert_eq!(send(b, &bia, a, &ana, false).await.applied, 1);
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM action_items")
            .fetch_one(a)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn a_team_cannot_touch_what_is_personal() {
        let db = app_db().await;
        let pool = db.pool();
        personal_rows(pool).await;
        note(pool, "mine", "Home").await;
        let root = teams::join(pool, "space-acme", "c1", "Acme").await.unwrap();
        let team = Scope::Team(acme(&root, "ana"));
        let row = |table: &str, id: &str, values: Value| IncomingRow {
            table: table.into(),
            row_id: id.into(),
            row: values.as_object().cloned(),
            mine: false,
        };
        let hostile = [
            row(
                "synced_preferences",
                "pref",
                serde_json::json!({"id": "pref", "value_json": "2"}),
            ),
            row(
                "humans",
                "friend",
                serde_json::json!({"id": "friend", "name": "X"}),
            ),
            row("daily_notes", "day", Value::Null),
            row(
                "sessions",
                "mine",
                serde_json::json!({"id": "mine", "title": "X"}),
            ),
            row("sessions", "mine", Value::Null),
            row(
                "session_documents",
                "doc-mine",
                serde_json::json!({"id": "doc-mine", "session_id": "mine", "body": "X"}),
            ),
            row(
                "session_documents",
                "new",
                serde_json::json!({"id": "new", "session_id": "mine", "body": "X"}),
            ),
            row(
                "folders",
                "f-home",
                serde_json::json!({"id": "f-home", "path": "X"}),
            ),
        ];
        let report = apply_in(pool, &team, &hostile, Waiting::Newest)
            .await
            .unwrap();
        assert_eq!((report.applied, report.refused), (0, hostile.len()));
        // A path cannot climb out of the team's folder either.
        let climb = [row(
            "sessions",
            "s",
            serde_json::json!({"id": "s", "folder_path": "../Home"}),
        )];
        apply_in(pool, &team, &climb, Waiting::Keep).await.unwrap();
        let folder: String = sqlx::query_scalar("SELECT folder_path FROM sessions WHERE id = 's'")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(folder, "Acme/Home");
    }

    #[tokio::test]
    async fn a_note_given_on_one_device_moves_on_the_others_too() {
        let laptop = app_db().await;
        let desk = app_db().await;
        let (laptop, desk) = (laptop.pool(), desk.pool());
        note(laptop, "talk", "Home").await;
        relay(laptop, desk).await;
        let on_laptop = acme(
            &teams::join(laptop, "space-acme", "c", "Acme")
                .await
                .unwrap(),
            "ana",
        );
        let on_desk = acme(
            &teams::join(desk, "space-acme", "c", "Acme").await.unwrap(),
            "ana",
        );
        run(
            desk,
            "UPDATE sessions SET title = 'edited' WHERE id = 'talk'",
        )
        .await;
        let stale: Vec<IncomingRow> = pending(desk, 100)
            .await
            .unwrap()
            .iter()
            .map(|row| open_change(&to_plain_change(row, 1), "own", None).unwrap())
            .collect();
        run(desk, "DELETE FROM e2ee_dirty_rows").await;

        teams::give(laptop, "talk", "space-acme", "").await.unwrap();
        teams::release(laptop, "talk").await.unwrap();
        assert_eq!(
            send(laptop, &on_laptop, desk, &on_desk, true).await.refused,
            0
        );
        let home: String =
            sqlx::query_scalar("SELECT space_id FROM session_spaces WHERE session_id = 'talk'")
                .fetch_one(desk)
                .await
                .unwrap();
        assert_eq!(home, "space-acme");

        // The personal space is told to forget it, which must not delete it here.
        let report = relay(laptop, desk).await;
        assert!(report.refused >= 7, "{report:?}");
        assert_eq!(sessions(desk).await.len(), 1);
        assert!(pending(laptop, 100).await.unwrap().is_empty());
        // Nor does a stale personal edit of it take it back.
        let report = apply(laptop, &stale, Waiting::Newest).await.unwrap();
        assert_eq!(report.applied, 0);
    }

    #[tokio::test]
    async fn leaving_a_team_deletes_nothing_for_it() {
        let db = app_db().await;
        let pool = db.pool();
        note(pool, "mine", "Home").await;
        let root = teams::join(pool, "space-acme", "c1", "Acme").await.unwrap();
        let team = acme(&root, "ana");
        note(pool, "sent", "Acme").await;
        teams::release(pool, "sent").await.unwrap();
        let other = app_db().await;
        let there = acme(
            &teams::join(other.pool(), "space-acme", "c", "Acme")
                .await
                .unwrap(),
            "bia",
        );
        send(pool, &team, other.pool(), &there, false).await;
        note(pool, "waiting", "Acme").await;

        let removed = teams::leave(pool, "space-acme", true).await.unwrap();
        assert_eq!(removed, vec!["sent".to_string()]);
        let personal = keys(&pending(pool, 1000).await.unwrap());
        assert!(
            !personal
                .iter()
                .any(|k| k.contains("sent") && !k.starts_with("tags/")),
            "{personal:?}"
        );
        assert!(!personal.contains("sessions/waiting"));

        let root = teams::join(pool, "space-acme", "c1", "Acme").await.unwrap();
        let back = teams::pending(pool, &Scope::Team(acme(&root, "ana")), 1000)
            .await
            .unwrap();
        assert!(back.is_empty(), "{back:?}");
    }

    #[tokio::test]
    async fn a_copy_for_oneself_is_a_new_personal_note() {
        let db = app_db().await;
        let pool = db.pool();
        teams::join(pool, "space-acme", "c1", "Acme").await.unwrap();
        note(pool, "theirs", "Acme").await;
        teams::release(pool, "theirs").await.unwrap();
        let copy = teams::copy_to_library(pool, "theirs").await.unwrap();
        let personal = keys(&pending(pool, 1000).await.unwrap());
        assert!(personal.contains(&format!("sessions/{copy}")));
        let (body, folder): (String, String) = sqlx::query_as(
            "SELECT d.body, s.folder_path FROM session_documents d JOIN sessions s ON s.id = d.session_id WHERE s.id = ?",
        )
        .bind(&copy)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!((body.as_str(), folder.as_str()), ("body", ""));
    }
}
