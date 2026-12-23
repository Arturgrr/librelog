use std::sync::Arc;

use anlg_server_core::engine::{EngineRouter, fake::FakeEngine};
use anlg_server_core::{AppState, Parts, blob, config, db, policy};
use anlg_server_protocol::{CreateSpace, PairRequest, ServerKind};

use super::*;

/// A real server on a free port, as the app reaches one.
async fn server() -> (Client, AppState, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = db::Db::connect(&format!("sqlite://{}", dir.path().join("s.db").display()))
        .await
        .unwrap();
    let state = AppState::new(Parts {
        db,
        blobs: blob::Blobs::memory(),
        config: config::Config::for_tests(ServerKind::SelfHosted, dir.path().to_path_buf()),
        policy: Arc::new(policy::SelfHosted),
        engine: EngineRouter::new(Some(Arc::new(FakeEngine)), None),
        mailer: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = anlg_server_core::router(state.clone());
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (
        Client::new(&format!("http://{addr}"), None).unwrap(),
        state,
        dir,
    )
}

async fn pair(client: &Client, code: String, name: &str) -> (Client, String) {
    let paired = client
        .pair(&PairRequest {
            code,
            device_name: name.into(),
            platform: "linux".into(),
            public_key: None,
            user_name: Some("Artur".into()),
        })
        .await
        .unwrap();
    (client.with_token(paired.token), paired.device.id)
}

async fn app_db() -> anlg_db_core::Db {
    let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
    anlg_db_app::prepare_schema(&db).await.unwrap();
    db
}

async fn write_session(pool: &SqlitePool, id: &str, title: &str) {
    sqlx::query(
        "INSERT INTO sessions (id, title, folder_path, workspace_id)
         VALUES (?, ?, '', (SELECT json_extract(value_json, '$.workspace_id') FROM app_settings WHERE id = 'cloudsync_workspace_binding'))
         ON CONFLICT (id) DO UPDATE SET title = excluded.title",
    )
    .bind(id)
    .bind(title)
    .execute(pool)
    .await
    .unwrap();
}

async fn title(pool: &SqlitePool, id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT title FROM sessions WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[test]
fn a_typed_address_gets_a_scheme() {
    assert_eq!(
        normalize_url("librelog.example.com/").unwrap(),
        "https://librelog.example.com"
    );
    assert_eq!(
        normalize_url("localhost:8787").unwrap(),
        "http://localhost:8787"
    );
    assert!(normalize_url("ftp://x").is_err());
}

async fn two_devices(encrypted: bool) {
    let (anonymous, state, _dir) = server().await;
    let owner_code = anlg_server_core::auth::ensure_owner_code(&state)
        .await
        .unwrap()
        .unwrap();
    let (mac, mac_id) = pair(&anonymous, owner_code, "Mac").await;
    let second: anlg_server_protocol::PairingCode = mac
        .post("/v1/pairing-codes", &serde_json::json!({}))
        .await
        .unwrap();
    let (pc, pc_id) = pair(&anonymous, second.code, "PC").await;

    let key = WorkspaceKey::generate().unwrap();
    let space = mac
        .create_space(&CreateSpace {
            name: "Pessoal".into(),
            team: false,
            encrypted: Some(encrypted),
            key_id: encrypted.then(|| key.key_id().to_string()),
        })
        .await
        .unwrap();
    let key = encrypted.then_some(&key);

    let a = app_db().await;
    let b = app_db().await;
    write_session(a.pool(), "s1", "Reunião de planejamento").await;
    let first = sync_space(
        &mac,
        a.pool(),
        SyncTarget {
            space_id: &space.id,
            scope: &Scope::Library,
            own_devices: &[],
            writes: true,
            key,
            device_id: &mac_id,
            cursor: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(first.pushed, 1);

    let received = sync_space(
        &pc,
        b.pool(),
        SyncTarget {
            space_id: &space.id,
            scope: &Scope::Library,
            own_devices: &[],
            writes: true,
            key,
            device_id: &pc_id,
            cursor: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(received.applied, 1, "{received:?}");
    assert_eq!(
        title(b.pool(), "s1").await.as_deref(),
        Some("Reunião de planejamento")
    );

    // An edit on the second device comes back to the first.
    write_session(b.pool(), "s1", "Planejamento 2027").await;
    sync_space(
        &pc,
        b.pool(),
        SyncTarget {
            space_id: &space.id,
            scope: &Scope::Library,
            own_devices: &[],
            writes: true,
            key,
            device_id: &pc_id,
            cursor: received.cursor,
        },
    )
    .await
    .unwrap();
    sync_space(
        &mac,
        a.pool(),
        SyncTarget {
            space_id: &space.id,
            scope: &Scope::Library,
            own_devices: &[],
            writes: true,
            key,
            device_id: &mac_id,
            cursor: first.cursor,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        title(a.pool(), "s1").await.as_deref(),
        Some("Planejamento 2027")
    );

    // What the server stored: readable for a plain space, sealed for an encrypted one.
    let stored: Vec<String> = sqlx::query_scalar("SELECT payload FROM changes")
        .fetch_all(state.db.pool())
        .await
        .unwrap();
    assert_eq!(
        stored.iter().any(|p| p.contains("Planejamento 2027")),
        !encrypted
    );
}

#[tokio::test]
async fn two_devices_sync_a_plain_space() {
    two_devices(false).await;
}

#[tokio::test]
async fn two_devices_sync_an_encrypted_space_the_server_cannot_read() {
    two_devices(true).await;
}

async fn owner(client: &Client, state: &AppState) -> (Client, String) {
    let code = anlg_server_core::auth::ensure_owner_code(state)
        .await
        .unwrap()
        .unwrap();
    pair(client, code, "Mac").await
}

#[tokio::test]
async fn an_account_moves_to_another_server_once() {
    let (old, old_state, _old_dir) = server().await;
    let (new, new_state, _new_dir) = server().await;
    let (old, old_device) = owner(&old, &old_state).await;
    let (new, new_device) = owner(&new, &new_state).await;
    let recovery = anlg_e2ee::RecoveryKey::generate().unwrap();

    for (name, encrypted) in [("Trabalho", false), ("Pessoal", true)] {
        let space = old
            .create_space(&CreateSpace {
                name: name.into(),
                team: false,
                encrypted: Some(encrypted),
                key_id: None,
            })
            .await
            .unwrap();
        let key = encrypted.then(|| recovery.workspace_key(&space.id).unwrap());
        let db = app_db().await;
        write_session(db.pool(), &format!("note-{name}"), name).await;
        sync_space(
            &old,
            db.pool(),
            SyncTarget {
                space_id: &space.id,
                scope: &Scope::Library,
                own_devices: &[],
                writes: true,
                key: key.as_ref(),
                device_id: &old_device,
                cursor: 0,
            },
        )
        .await
        .unwrap();
        if encrypted {
            continue;
        }
        old.upload(
            &CreateFile {
                space_id: Some(space.id.clone()),
                kind: FileKind::Capture,
                name: "tela.mp4".into(),
                mime: "video/mp4".into(),
                size_bytes: 11,
                sha256: None,
                encrypted: false,
                parent_id: None,
            },
            b"video bytes",
        )
        .await
        .unwrap();

        let bundle = tempfile::tempdir().unwrap();
        std::fs::create_dir(bundle.path().join("frames")).unwrap();
        for (file, text) in [
            (
                "annotation.json",
                r#"{"id":"annotation-1","createdAtMs":5,"durationMs":9,"extra":true}"#,
            ),
            ("summary.md", "O botão está torto"),
            ("contact-sheet.png", "png"),
            ("frames/frame-01.png", "frame"),
            ("review.json", "{}"),
        ] {
            std::fs::write(bundle.path().join(file), text).unwrap();
        }
        for _ in 0..2 {
            let sent = upload_annotation(&old, &space.id, bundle.path())
                .await
                .unwrap();
            assert_eq!(sent.files.len(), 2, "sent once: {:?}", sent.files);
        }
    }

    let copy = async || {
        copy_account(
            &old,
            &new,
            CopyTarget {
                recovery: Some(&recovery),
                device_id: &new_device,
            },
            |_| {},
        )
        .await
        .unwrap()
    };
    let report = copy().await;
    assert_eq!(report.problems, Vec::<String>::new());
    assert!(report.records >= 2);
    assert_eq!((report.files, report.annotations), (1, 1));

    // The notes open on the new server, the encrypted ones with the same recovery key.
    for space in new.spaces().await.unwrap() {
        if !["Trabalho", "Pessoal"].contains(&space.name.as_str()) {
            continue;
        }
        let key = space
            .encrypted
            .then(|| recovery.workspace_key(&space.id).unwrap());
        let db = app_db().await;
        sync_space(
            &new,
            db.pool(),
            SyncTarget {
                space_id: &space.id,
                scope: &Scope::Library,
                own_devices: &[],
                writes: true,
                key: key.as_ref(),
                device_id: "another",
                cursor: 0,
            },
        )
        .await
        .unwrap();
        let id = format!("note-{}", space.name);
        assert_eq!(title(db.pool(), &id).await.as_deref(), Some(&*space.name));
    }
    let manifest: Value = new
        .get("/v1/annotations/annotation-1/manifest")
        .await
        .unwrap();
    assert_eq!(manifest["extra"], true);

    let again = copy().await;
    assert_eq!((again.records, again.files, again.annotations), (0, 0, 0));
}

/// Two people on a company's server, each with notes of their own: what one
/// records for the company reaches the other, and nothing else leaves.
#[tokio::test]
async fn a_company_gets_its_notes_and_nothing_personal() {
    let (anonymous, state, _dir) = server().await;
    let (ana, ana_id) = owner(&anonymous, &state).await;
    let invite: anlg_server_protocol::PairingCode = ana
        .post(
            "/v1/pairing-codes",
            &serde_json::json!({ "newUser": { "role": "member" } }),
        )
        .await
        .unwrap();
    let (bia, bia_id) = pair(&anonymous, invite.code, "PC").await;
    let space = ana
        .create_space(&CreateSpace {
            name: "Acme".into(),
            team: true,
            encrypted: None,
            key_id: None,
        })
        .await
        .unwrap();
    let invitation: anlg_server_protocol::CreatedInvitation = ana
        .post(
            &format!("/v1/spaces/{}/invitations", space.id),
            &serde_json::json!({ "role": "editor" }),
        )
        .await
        .unwrap();
    let _: Value = bia
        .post(
            "/v1/invitations/accept",
            &serde_json::json!({ "token": invitation.token }),
        )
        .await
        .unwrap();

    let a = app_db().await;
    let b = app_db().await;
    write_session(a.pool(), "therapy", "Terapia de terça").await;
    write_session(b.pool(), "diary", "Diário da Bia").await;
    write_session(a.pool(), "sales", "Venda para o cliente").await;
    let mut scopes = Vec::new();
    for (pool, client) in [(a.pool(), &ana), (b.pool(), &bia)] {
        let me = client.me().await.unwrap();
        scopes.push(Scope::Team(anlg_server_sync::Team {
            space_id: space.id.clone(),
            root_folder: teams::join(pool, &space.id, "c", "Acme").await.unwrap(),
            user_id: me.id,
            user_name: me.name,
        }));
    }
    teams::give(a.pool(), "sales", &space.id, "").await.unwrap();
    let sync = async |client: &Client, pool: &SqlitePool, device: &str, scope: &Scope| {
        sync_space(
            client,
            pool,
            SyncTarget {
                space_id: &space.id,
                scope,
                own_devices: &[],
                writes: true,
                key: None,
                device_id: device,
                cursor: 0,
            },
        )
        .await
        .unwrap()
    };
    // While it waits, not even its title is on the server.
    assert_eq!(sync(&ana, a.pool(), &ana_id, &scopes[0]).await.pushed, 0);
    teams::release(a.pool(), "sales").await.unwrap();
    assert_eq!(sync(&ana, a.pool(), &ana_id, &scopes[0]).await.pushed, 1);
    sync(&bia, b.pool(), &bia_id, &scopes[1]).await;
    assert_eq!(
        title(b.pool(), "sales").await.as_deref(),
        Some("Venda para o cliente")
    );
    let stored: Vec<String> = sqlx::query_scalar("SELECT payload FROM changes")
        .fetch_all(state.db.pool())
        .await
        .unwrap();
    assert_eq!(stored.len(), 1, "{stored:?}");
}
