use std::sync::Arc;

use anlg_server_protocol::{PushChanges, ServerKind};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::engine::{EngineRouter, fake::FakeEngine};
use crate::{AppState, Parts, blob, config, db, policy};

struct Harness {
    state: AppState,
    app: Router,
    _dir: tempfile::TempDir,
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

impl Harness {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::connect(&database_url(&dir).await).await.unwrap();
        let state = AppState::new(Parts {
            db,
            blobs: blob::Blobs::memory(),
            config: config::Config::for_tests(ServerKind::SelfHosted, dir.path().to_path_buf()),
            policy: Arc::new(policy::SelfHosted),
            engine: EngineRouter::new(Some(Arc::new(FakeEngine)), None),
            mailer: None,
        });
        let app = crate::router(state.clone());
        Self {
            state,
            app,
            _dir: dir,
        }
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();
        Reply {
            status,
            headers,
            body,
        }
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let body = match body {
            Some(body) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(body.to_string())
            }
            None => Body::empty(),
        };
        self.send(request.body(body).unwrap()).await
    }

    /// Pairs a device with the owner's first code, as the app does.
    async fn owner(&self) -> String {
        let code = crate::auth::ensure_owner_code(&self.state)
            .await
            .unwrap()
            .expect("a fresh server offers an owner code");
        let reply = self
            .call(
                "POST",
                "/v1/pair",
                None,
                Some(json!({ "code": code, "deviceName": "Mac", "platform": "macos", "userName": "Artur" })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.json());
        reply.json()["token"].as_str().unwrap().to_string()
    }

    async fn space(&self, token: &str, name: &str) -> String {
        self.new_space(token, name, true).await
    }

    async fn new_space(&self, token: &str, name: &str, team: bool) -> String {
        let reply = self
            .call(
                "POST",
                "/v1/spaces",
                Some(token),
                Some(json!({ "name": name, "team": team })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.json());
        reply.json()["id"].as_str().unwrap().to_string()
    }

    async fn upload(&self, token: &str, kind: &str, mime: &str, bytes: &[u8]) -> String {
        let reply = self
            .call(
                "POST",
                "/v1/files",
                Some(token),
                Some(json!({
                    "kind": kind, "name": "file", "mime": mime,
                    "sizeBytes": bytes.len(), "encrypted": false,
                })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.json());
        let id = reply.json()["id"].as_str().unwrap().to_string();
        let part = self
            .send(
                Request::put(format!("/v1/files/{id}/parts/0"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::from(bytes.to_vec()))
                    .unwrap(),
            )
            .await;
        assert_eq!(part.status, StatusCode::NO_CONTENT, "{:?}", part.json());
        let done = self
            .call(
                "POST",
                &format!("/v1/files/{id}/complete"),
                Some(token),
                None,
            )
            .await;
        assert_eq!(done.json()["status"], "ready", "{:?}", done.json());
        id
    }

    async fn mcp(&self, token: Option<&str>, method: &str, params: Value) -> Reply {
        let mut request = Request::post("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header(header::HOST, "api.test")
            .header("mcp-protocol-version", "2026-07-28")
            .header("mcp-method", method);
        if let Some(name) = params.get("name").and_then(Value::as_str) {
            request = request.header("mcp-name", name);
        }
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let mut params = params;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }
}

/// SQLite in a temporary folder, or a fresh Postgres database when
/// `LIBRELOG_TEST_POSTGRES` names a server, as in `postgres://user:pass@host`.
async fn database_url(dir: &tempfile::TempDir) -> String {
    match std::env::var("LIBRELOG_TEST_POSTGRES") {
        Ok(base) if !base.is_empty() => {
            sqlx::any::install_default_drivers();
            let base = base.trim_end_matches('/');
            let admin = sqlx::AnyPool::connect(&format!("{base}/postgres"))
                .await
                .unwrap();
            let name = format!("librelog_test_{}", crate::util::new_id().replace('-', ""));
            sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
                .execute(&admin)
                .await
                .unwrap();
            format!("{base}/{name}")
        }
        _ => format!("sqlite://{}", dir.path().join("server.db").display()),
    }
}

async fn app_db() -> anlg_db_core::Db {
    let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
    anlg_db_app::prepare_schema(&db).await.unwrap();
    db
}

#[tokio::test]
async fn the_first_device_becomes_the_owner_and_a_code_works_once() {
    let h = Harness::new().await;
    assert_eq!(
        h.call("GET", "/v1/me", None, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let code = crate::auth::ensure_owner_code(&h.state)
        .await
        .unwrap()
        .unwrap();
    let pair = |code: String| {
        h.call(
            "POST",
            "/v1/pair",
            None,
            Some(json!({ "code": code, "deviceName": "Mac", "platform": "macos" })),
        )
    };
    let first = pair(code.clone()).await;
    assert_eq!(first.status, StatusCode::OK);
    let token = first.json()["token"].as_str().unwrap().to_string();
    let me = h.call("GET", "/v1/me", Some(&token), None).await.json();
    assert_eq!(me["role"], "owner");

    assert_ne!(pair(code).await.status, StatusCode::OK);
    assert!(
        crate::auth::ensure_owner_code(&h.state)
            .await
            .unwrap()
            .is_none()
    );

    // A removed device loses access on its next request.
    let device = first.json()["device"]["id"].as_str().unwrap().to_string();
    let other = h
        .call("POST", "/v1/pairing-codes", Some(&token), Some(json!({})))
        .await
        .json();
    let second = pair(other["code"].as_str().unwrap().to_string()).await;
    let second_token = second.json()["token"].as_str().unwrap().to_string();
    let removed = h
        .call(
            "DELETE",
            &format!("/v1/devices/{device}"),
            Some(&second_token),
            None,
        )
        .await;
    assert!(removed.status.is_success(), "{:?}", removed.json());
    assert_eq!(
        h.call("GET", "/v1/me", Some(&token), None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn notes_pushed_by_one_device_reach_another_and_mcp() {
    let h = Harness::new().await;
    let token = h.owner().await;
    let space = h.space(&token, "Pessoal").await;

    let app = app_db().await;
    sqlx::query(
        "INSERT INTO sessions (id, title, folder_path, workspace_id)
         VALUES ('s1', 'Planejamento trimestral', 'work', (SELECT json_extract(value_json, '$.workspace_id') FROM app_settings WHERE id = 'cloudsync_workspace_binding'))",
    )
    .execute(app.pool())
    .await
    .unwrap();
    let pending = anlg_server_sync::pending(app.pool(), 100).await.unwrap();
    let changes = pending
        .iter()
        .map(|row| anlg_server_sync::to_plain_change(row, 1))
        .collect();
    let body = serde_json::to_value(PushChanges {
        base_seq: 0,
        changes,
    })
    .unwrap();
    let pushed = h
        .call(
            "POST",
            &format!("/v1/spaces/{space}/changes"),
            Some(&token),
            Some(body),
        )
        .await;
    assert_eq!(pushed.status, StatusCode::OK, "{:?}", pushed.json());
    assert_eq!(pushed.json()["headSeq"], 1);

    let pulled = h
        .call(
            "GET",
            &format!("/v1/spaces/{space}/changes?after=0"),
            Some(&token),
            None,
        )
        .await
        .json();
    assert_eq!(pulled["changes"].as_array().unwrap().len(), 1);

    h.state.replicas.catch_up(&h.state, &space).await.unwrap();

    // An agent without a token is pointed at OAuth.
    let anonymous = h.mcp(None, "tools/list", json!({})).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let challenge = anonymous.headers[header::WWW_AUTHENTICATE]
        .to_str()
        .unwrap();
    assert!(challenge.contains("http://api.test/.well-known/oauth-protected-resource"));

    let created = h
        .call(
            "POST",
            "/v1/tokens",
            Some(&token),
            Some(json!({ "name": "Agent", "scopes": ["read", "mcp"] })),
        )
        .await
        .json();
    let agent = created["token"].as_str().unwrap();
    let list = || {
        h.mcp(
            Some(agent),
            "tools/call",
            json!({ "name": "list_meetings", "arguments": {} }),
        )
    };
    // A connection reads nothing until the person chooses what it may read.
    let unscoped = String::from_utf8_lossy(&list().await.body).to_string();
    assert!(unscoped.contains("has no access yet"), "{unscoped}");
    let connection = format!("token:{}", created["info"]["id"].as_str().unwrap());
    let client_path = format!("/v1/mcp/clients/{connection}");
    let scope = |folders: Value, write: bool| {
        h.call(
            "PATCH",
            &client_path,
            Some(&token),
            Some(json!({ "scope": { "spaceIds": [space], "folders": folders, "writeNotes": write } })),
        )
    };
    assert_eq!(
        scope(json!(["work"]), false).await.status,
        StatusCode::NO_CONTENT
    );
    let listed = list().await;
    assert_eq!(
        listed.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&listed.body)
    );
    let text = String::from_utf8_lossy(&listed.body);
    assert!(text.contains("Planejamento trimestral"), "{text}");

    // Other folders stay out of reach, even by id.
    scope(json!(["home"]), false).await;
    let text = String::from_utf8_lossy(&list().await.body).to_string();
    assert!(!text.contains("Planejamento trimestral"), "{text}");
    let direct = h
        .mcp(
            Some(agent),
            "tools/call",
            json!({ "name": "get_meeting", "arguments": { "meeting_id": "s1" } }),
        )
        .await;
    assert!(String::from_utf8_lossy(&direct.body).contains("not found"));

    // Writing needs its own permission, stays in the connection's folders and can be undone.
    let create = |folder: &str| {
        h.mcp(
            Some(agent),
            "tools/call",
            json!({ "name": "create_note", "arguments": { "title": "Plano do agente", "markdown": "Oi", "folder_path": folder } }),
        )
    };
    let refused = String::from_utf8_lossy(&create("home").await.body).to_string();
    assert!(refused.contains("reads only"), "{refused}");
    scope(json!(["home"]), true).await;
    let outside = String::from_utf8_lossy(&create("work").await.body).to_string();
    assert!(outside.contains("writes only in its folders"), "{outside}");
    let created_note = create("home").await;
    let text = String::from_utf8_lossy(&created_note.body).to_string();
    assert!(text.contains("\"undoable\":true"), "{text}");
    let pulled = h
        .call(
            "GET",
            &format!("/v1/spaces/{space}/changes?after=1"),
            Some(&token),
            None,
        )
        .await
        .json();
    let tables: Vec<&str> = pulled["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["change"]["table"].as_str())
        .collect();
    assert!(tables.contains(&"sessions"), "{pulled}");

    let history = h
        .call("GET", "/v1/mcp/activity?writes=true", Some(&token), None)
        .await
        .json();
    let entry = &history[0];
    assert_eq!(entry["tool"], "create_note");
    assert_eq!(entry["canUndo"], true);
    let undone = h
        .call(
            "POST",
            &format!("/v1/mcp/activity/{}/undo", entry["id"].as_str().unwrap()),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(undone.status, StatusCode::OK, "{:?}", undone.json());
    h.state.replicas.catch_up(&h.state, &space).await.unwrap();
    let replica = h.state.replicas.get(&space).await.unwrap();
    let left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sessions WHERE title = 'Plano do agente' AND deleted_at IS NULL",
    )
    .fetch_one(replica.pool())
    .await
    .unwrap();
    assert_eq!(left, 0);

    // A connection turned off in the app is refused.
    h.call(
        "PATCH",
        &format!("/v1/mcp/clients/{connection}"),
        Some(&token),
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(list().await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn agents_read_labels_for_private_data_and_write_the_real_values() {
    let h = Harness::new().await;
    let token = h.owner().await;
    let space = h.space(&token, "Pessoal").await;
    let agent = h
        .call(
            "POST",
            "/v1/tokens",
            Some(&token),
            Some(json!({ "name": "Agent", "scopes": ["read", "mcp"] })),
        )
        .await
        .json();
    let key = agent["token"].as_str().unwrap().to_string();
    h.call(
        "PATCH",
        &format!("/v1/mcp/clients/token:{}", agent["info"]["id"].as_str().unwrap()),
        Some(&token),
        Some(json!({ "scope": { "spaceIds": [space], "allMeetings": true, "annotations": true, "writeNotes": true } })),
    )
    .await;
    let call = async |name: &str, arguments: Value| {
        let reply = h
            .mcp(
                Some(&key),
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            )
            .await;
        String::from_utf8_lossy(&reply.body).into_owned()
    };
    let stored = async |sql: &'static str| -> String {
        let replica = h.state.replicas.get(&space).await.unwrap();
        sqlx::query_scalar(sql)
            .fetch_one(replica.pool())
            .await
            .unwrap()
    };

    let cpf = "529.982.247-25";
    let made = call(
        "create_note",
        json!({ "title": "Cadastro", "markdown": format!("CPF do Ivo: {cpf}, ivo@example.com") }),
    )
    .await;
    assert!(made.contains("\"undoable\":true"), "{made}");
    let id = stored("SELECT id FROM sessions").await;
    let read = call("get_meeting", json!({ "meeting_id": id })).await;
    // E-mails are hidden only when chosen.
    assert!(
        !read.contains(cpf) && read.contains("ivo@example.com"),
        "{read}"
    );
    let at = read.find("[CPF ").expect("a label");
    let label = read[at..=at + read[at..].find(']').unwrap()].to_string();

    // The label becomes the value again in what the agent writes, and in
    // nothing it reads.
    let added = call(
        "append_to_note",
        json!({ "meeting_id": id, "markdown": format!("Confirmado: {label}") }),
    )
    .await;
    assert!(added.contains("\"undoable\":true"), "{added}");
    let body = stored("SELECT body FROM session_documents").await;
    assert_eq!(body.matches(cpf).count(), 2, "{body}");
    let unknown = call(
        "rename_note",
        json!({ "meeting_id": id, "title": "Dados de [CPF 7]" }),
    )
    .await;
    assert!(unknown.contains("stands for no value"), "{unknown}");
    let renamed = call(
        "rename_note",
        json!({ "meeting_id": id, "title": format!("Dados de {label}") }),
    )
    .await;
    assert!(
        renamed.contains(&label) && !renamed.contains(cpf),
        "{renamed}"
    );
    assert_eq!(
        stored("SELECT title FROM sessions").await,
        format!("Dados de {cpf}")
    );
    let moved = call(
        "move_note",
        json!({ "meeting_id": id, "folder_path": "Clientes/Ivo" }),
    )
    .await;
    assert!(moved.contains("\"undoable\":true"), "{moved}");
    assert_eq!(
        stored("SELECT folder_path FROM sessions").await,
        "Clientes/Ivo"
    );

    // The person chooses what is hidden.
    let choose = |hide: Value| {
        h.call(
            "PUT",
            "/v1/mcp/privacy",
            Some(&token),
            Some(json!({ "hide": hide })),
        )
    };
    assert_eq!(
        choose(json!(["everything"])).await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        choose(json!(["emails"])).await.status,
        StatusCode::NO_CONTENT
    );
    let read = call("get_meeting", json!({ "meeting_id": id })).await;
    assert!(
        read.contains(cpf) && !read.contains("ivo@example.com"),
        "{read}"
    );
}

#[test]
fn hiding_private_data_keeps_download_links() {
    let kinds = json!(["cards", "documents", "emails", "phones", "secrets"]);
    let mut redactor =
        anlg_pii::Redactor::new(anlg_pii::kinds_from_setting(Some(&kinds.to_string())).unwrap());
    for _ in 0..2_000 {
        let link = format!(
            "https://log.example.com/v1/files/{}/signed?k={}.{}",
            crate::util::new_id(),
            crate::util::now_ms(),
            crate::util::hex(&crate::util::random_bytes::<32>()),
        );
        let mut answer = json!({ "files": [{ "name": "recording.mp4", "url": link }] });
        redactor.redact_json(&mut answer);
        assert_eq!(answer["files"][0]["url"], link);
    }
}

#[tokio::test]
async fn agents_work_annotations_as_tasks_and_the_person_can_undo_it() {
    let h = Harness::new().await;
    let token = h.owner().await;
    let space = h.space(&token, "Produto").await;
    let created = h
        .call(
            "POST",
            "/v1/annotations",
            Some(&token),
            Some(json!({
                "spaceId": space,
                "manifest": { "id": "ann-1", "createdAtMs": 1000, "durationMs": 4000,
                  "target": { "app": "Safari", "windowTitle": "Checkout" },
                  "transcript": { "text": "this button is cut off" },
                  "gestures": [{ "id": "g1", "kind": "click", "t0": 900, "t1": 950, "at": [0.5, 0.9],
                    "count": 1, "label": "Pay", "role": "button", "description": "clicked Pay",
                    "frame": "frames/01.png" }],
                  "gaps": ["The microphone was off."] },
                "summary": "1. The pay button is cut off at the bottom."
            })),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{:?}", created.json());
    let frame = h
        .call(
            "POST",
            "/v1/files",
            Some(&token),
            Some(
                json!({ "spaceId": space, "kind": "annotation", "name": "frames/01.png",
              "mime": "image/png", "sizeBytes": 4, "encrypted": false, "parentId": "ann-1" }),
            ),
        )
        .await
        .json();
    let frame_id = frame["id"].as_str().unwrap().to_string();
    h.send(
        Request::put(format!("/v1/files/{frame_id}/parts/0"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(vec![137u8, 80, 78, 71]))
            .unwrap(),
    )
    .await;
    let done = h
        .call(
            "POST",
            &format!("/v1/files/{frame_id}/complete"),
            Some(&token),
            Some(json!({})),
        )
        .await;
    assert!(done.status.is_success(), "{:?}", done.json());

    let agent = h
        .call(
            "POST",
            "/v1/tokens",
            Some(&token),
            Some(json!({ "name": "Claude Code", "scopes": ["read", "mcp"] })),
        )
        .await
        .json();
    let key = agent["token"].as_str().unwrap().to_string();
    let connection = format!("token:{}", agent["info"]["id"].as_str().unwrap());
    let call = |name: &str, arguments: Value| {
        h.mcp(
            Some(&key),
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    };
    // Initialize the connection so it can be scoped.
    call("list_spaces", json!({})).await;
    let scoped = h
        .call(
            "PATCH",
            &format!("/v1/mcp/clients/{connection}"),
            Some(&token),
            Some(json!({ "scope": { "spaceIds": [space], "annotations": true } })),
        )
        .await;
    assert_eq!(scoped.status, StatusCode::NO_CONTENT, "{:?}", scoped.json());

    let listed =
        String::from_utf8_lossy(&call("list_annotations", json!({})).await.body).to_string();
    assert!(
        listed.contains("ann-1") && listed.contains("this button is cut off"),
        "{listed}"
    );
    let detail = String::from_utf8_lossy(
        &call("get_annotation", json!({ "annotation_id": "ann-1" }))
            .await
            .body,
    )
    .to_string();
    for part in [
        "\"kind\":\"click\"",
        "\"label\":\"Pay\"",
        "\"key_frame\":\"frames/01.png\"",
        "\"not_captured\":[\"The microphone was off.\"]",
    ] {
        assert!(detail.contains(part), "{part}: {detail}");
    }
    let frame = String::from_utf8_lossy(
        &call(
            "get_annotation_frame",
            json!({ "annotation_id": "ann-1", "name": "frames/01.png" }),
        )
        .await
        .body,
    )
    .to_string();
    assert!(frame.contains("\"type\":\"image\""), "{frame}");

    let resolved = call(
        "resolve_annotation",
        json!({ "annotation_id": "ann-1", "comment": "Fixed the padding", "link": "https://github.com/x/y/pull/1" }),
    )
    .await;
    assert_eq!(resolved.status, StatusCode::OK);
    let annotation = h
        .call("GET", "/v1/annotations/ann-1", Some(&token), None)
        .await
        .json();
    assert_eq!(annotation["status"], "resolved");
    assert_eq!(annotation["resolvedBy"], "Claude Code");
    assert_eq!(annotation["replies"][0]["agent"], true);

    let history = h
        .call("GET", "/v1/mcp/activity?writes=true", Some(&token), None)
        .await
        .json();
    assert_eq!(history[0]["summary"], "Resolved an annotation");
    h.call(
        "POST",
        &format!(
            "/v1/mcp/activity/{}/undo",
            history[0]["id"].as_str().unwrap()
        ),
        Some(&token),
        None,
    )
    .await;
    let annotation = h
        .call("GET", "/v1/annotations/ann-1", Some(&token), None)
        .await
        .json();
    assert_eq!(annotation["status"], "open");
}

#[tokio::test]
async fn an_agent_connects_through_oauth_after_approval_in_the_app() {
    let h = Harness::new().await;
    let token = h.owner().await;

    let client = h
        .call(
            "POST",
            "/oauth/register",
            None,
            Some(json!({ "client_name": "Claude", "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"] })),
        )
        .await;
    assert_eq!(client.status, StatusCode::CREATED);
    let client_id = client.json()["client_id"].as_str().unwrap().to_string();

    let verifier = "a-long-enough-code-verifier-for-pkce-0123456789abcdef";
    let challenge = crate::mcp::pkce_challenge(verifier);
    let page = h
        .call(
            "GET",
            &format!(
                "/oauth/authorize?response_type=code&client_id={client_id}&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback&state=xyz&code_challenge={challenge}&code_challenge_method=S256"
            ),
            None,
            None,
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    let (request_id, user_code): (String, String) =
        sqlx::query_as("SELECT id, user_code FROM oauth_requests")
            .fetch_one(h.state.db.pool())
            .await
            .unwrap();
    let status_path = format!("/oauth/authorize/{request_id}/status");
    assert_eq!(
        h.call("GET", &status_path, None, None).await.json()["status"],
        "pending"
    );

    let claimed = h
        .call(
            "POST",
            "/v1/mcp/approvals/claim",
            Some(&token),
            Some(json!({ "userCode": user_code.to_lowercase() })),
        )
        .await;
    assert_eq!(claimed.status, StatusCode::OK, "{:?}", claimed.json());
    assert_eq!(claimed.json()["clientName"], "Claude");
    let approved = h
        .call(
            "POST",
            &format!("/v1/mcp/approvals/{request_id}"),
            Some(&token),
            Some(json!({ "approve": true, "scopes": [] })),
        )
        .await;
    assert_eq!(
        approved.status,
        StatusCode::BAD_REQUEST,
        "a scope is required"
    );
    let space = h.space(&token, "Pessoal").await;
    let approved = h
        .call(
            "POST",
            &format!("/v1/mcp/approvals/{request_id}"),
            Some(&token),
            Some(json!({ "approve": true, "scopes": [], "scope": { "spaceIds": [space], "allMeetings": true } })),
        )
        .await;
    assert_eq!(approved.status, StatusCode::NO_CONTENT);

    let status = h.call("GET", &status_path, None, None).await.json();
    let redirect = url::Url::parse(status["redirect"].as_str().unwrap()).unwrap();
    let query: std::collections::HashMap<_, _> = redirect.query_pairs().into_owned().collect();
    assert_eq!(query["state"], "xyz");
    let code = query["code"].clone();
    // The code is handed out once.
    assert_eq!(
        h.call("GET", &status_path, None, None).await.json()["status"],
        "issued"
    );

    let exchange = |verifier: &str| {
        let form = format!(
            "grant_type=authorization_code&code={code}&client_id={client_id}&code_verifier={verifier}&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback"
        );
        h.send(
            Request::post("/oauth/token")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form))
                .unwrap(),
        )
    };
    let tokens = exchange(verifier).await;
    assert_eq!(tokens.status, StatusCode::OK, "{:?}", tokens.json());
    let access = tokens.json()["access_token"].as_str().unwrap().to_string();
    assert_eq!(exchange(verifier).await.json()["error"], "invalid_grant");

    let tools = h.mcp(Some(&access), "tools/list", json!({})).await;
    assert_eq!(
        tools.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&tools.body)
    );
    assert!(String::from_utf8_lossy(&tools.body).contains("semantic_search"));
    // The agent's token is for MCP only: the API would skip its scope.
    for path in ["/v1/spaces", "/v1/files", "/v1/annotations", "/v1/me"] {
        let read = h.call("GET", path, Some(&access), None).await;
        assert_eq!(read.status, StatusCode::FORBIDDEN, "{path}");
    }
    let space = h
        .call(
            "POST",
            "/v1/spaces",
            Some(&access),
            Some(json!({ "name": "x" })),
        )
        .await;
    assert_eq!(space.status, StatusCode::FORBIDDEN);

    let clients = h
        .call("GET", "/v1/mcp/clients", Some(&token), None)
        .await
        .json();
    assert_eq!(clients[0]["name"], "Claude");
    assert_eq!(clients[0]["scope"]["allMeetings"], true);
    h.call(
        "DELETE",
        &format!("/v1/mcp/clients/{client_id}"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        h.mcp(Some(&access), "tools/list", json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn uploads_are_read_back_by_range_and_transcribed_by_the_queue() {
    let h = Harness::new().await;
    let token = h.owner().await;
    let file = h.upload(&token, "audio", "audio/wav", b"ola mundo").await;

    let range = h
        .send(
            Request::get(format!("/v1/files/{file}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::RANGE, "bytes=4-8")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(range.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(range.body, b"mundo");

    crate::jobs::spawn_workers(h.state.clone());
    let job = h
        .call(
            "POST",
            "/v1/jobs",
            Some(&token),
            Some(json!({ "kind": "transcribe", "fileId": file })),
        )
        .await;
    assert_eq!(job.status, StatusCode::OK, "{:?}", job.json());
    let id = job.json()["id"].as_str().unwrap().to_string();
    let done = h
        .call("GET", &format!("/v1/jobs/{id}?wait=10"), Some(&token), None)
        .await
        .json();
    assert_eq!(done["status"], "done", "{done:?}");
    assert_eq!(done["result"]["text"], "ola mundo");
}

#[tokio::test]
async fn a_member_reads_a_space_and_a_viewer_cannot_write() {
    let h = Harness::new().await;
    let owner = h.owner().await;
    let space = h.space(&owner, "Equipe").await;
    let invite = h
        .call(
            "POST",
            "/v1/pairing-codes",
            Some(&owner),
            Some(json!({ "newUser": { "role": "member" } })),
        )
        .await;
    assert_eq!(invite.status, StatusCode::OK, "{:?}", invite.json());
    let guest = h
        .call(
            "POST",
            "/v1/pair",
            None,
            Some(json!({ "code": invite.json()["code"], "deviceName": "PC", "platform": "windows", "userName": "Bia" })),
        )
        .await
        .json();
    let guest_token = guest["token"].as_str().unwrap();
    assert_eq!(
        h.call(
            "GET",
            &format!("/v1/spaces/{space}"),
            Some(guest_token),
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    let invitation = h
        .call(
            "POST",
            &format!("/v1/spaces/{space}/invitations"),
            Some(&owner),
            Some(json!({ "role": "viewer" })),
        )
        .await;
    assert_eq!(invitation.status, StatusCode::OK, "{:?}", invitation.json());
    let accepted = h
        .call(
            "POST",
            "/v1/invitations/accept",
            Some(guest_token),
            Some(json!({ "token": invitation.json()["token"] })),
        )
        .await;
    assert_eq!(accepted.status, StatusCode::OK, "{:?}", accepted.json());
    assert_eq!(accepted.json()["role"], "viewer");

    let push = h
        .call(
            "POST",
            &format!("/v1/spaces/{space}/changes"),
            Some(guest_token),
            Some(json!({ "baseSeq": 0, "changes": [] })),
        )
        .await;
    assert_eq!(push.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_api_describes_itself() {
    let h = Harness::new().await;
    let info = h.call("GET", "/v1/info", None, None).await;
    assert_eq!(info.status, StatusCode::OK);
    assert_eq!(info.json()["kind"], "self_hosted");
    let doc = h.call("GET", "/v1/openapi.json", None, None).await.json();
    assert!(doc["paths"]["/v1/spaces/{space_id}/changes"]["post"].is_object());
    let metadata = h
        .call("GET", "/.well-known/oauth-authorization-server", None, None)
        .await
        .json();
    assert_eq!(metadata["token_endpoint"], "http://api.test/oauth/token");
}

#[tokio::test]
async fn a_note_shared_to_view_stays_read_only_for_an_editor() {
    let h = Harness::new().await;
    let owner = h.owner().await;
    let space = h.space(&owner, "Equipe").await;
    let code = h
        .call(
            "POST",
            "/v1/pairing-codes",
            Some(&owner),
            Some(json!({ "newUser": { "role": "member" } })),
        )
        .await
        .json();
    let guest = h
        .call(
            "POST",
            "/v1/pair",
            None,
            Some(json!({ "code": code["code"], "deviceName": "PC", "platform": "linux", "userName": "Bia" })),
        )
        .await
        .json();
    let guest_token = guest["token"].as_str().unwrap();
    let guest_id = guest["user"]["id"].as_str().unwrap();
    let invitation = h
        .call(
            "POST",
            &format!("/v1/spaces/{space}/invitations"),
            Some(&owner),
            Some(json!({ "role": "editor" })),
        )
        .await
        .json();
    let preview = h
        .call(
            "POST",
            "/v1/invitations/preview",
            Some(guest_token),
            Some(json!({ "token": invitation["token"] })),
        )
        .await;
    assert_eq!(preview.status, StatusCode::OK, "{:?}", preview.json());
    assert_eq!(preview.json()["spaceName"], "Equipe");
    h.call(
        "POST",
        "/v1/invitations/accept",
        Some(guest_token),
        Some(json!({ "token": invitation["token"] })),
    )
    .await;
    let share = h
        .call(
            "POST",
            &format!("/v1/spaces/{space}/shares"),
            Some(&owner),
            Some(json!({ "kind": "note", "resourceId": "n1", "userId": guest_id, "permission": "view" })),
        )
        .await;
    assert_eq!(share.status, StatusCode::OK, "{:?}", share.json());

    let push = |row: &str| {
        json!({ "baseSeq": 0, "changes": [{
            "recordId": format!("session_documents/{row}"),
            "table": "session_documents",
            "rowId": row,
            "deleted": false,
            "payload": json!({ "id": row, "body": "" }).to_string(),
            "editedAt": 1,
        }] })
    };
    let path = format!("/v1/spaces/{space}/changes");
    let blocked = h
        .call("POST", &path, Some(guest_token), Some(push("n1")))
        .await;
    assert_eq!(blocked.status, StatusCode::FORBIDDEN);
    let allowed = h
        .call("POST", &path, Some(guest_token), Some(push("n2")))
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{:?}", allowed.json());
}

#[tokio::test]
async fn a_backup_restores_into_a_new_server() {
    let h = Harness::new().await;
    let token = h.owner().await;
    let space = h.space(&token, "Arquivo").await;
    let file = h
        .upload(&token, "attachment", "text/plain", b"hello backup")
        .await;
    let target = tempfile::tempdir().unwrap();
    let backup = json!({
        "enabled": true, "endpoint": format!("file://{}", target.path().display()),
        "bucket": "librelog", "keep": 2,
    });
    let saved = h
        .call(
            "PATCH",
            "/v1/settings",
            Some(&token),
            Some(json!({ "backup": backup })),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.json());
    let made = h.call("POST", "/v1/backups", Some(&token), None).await;
    assert_eq!(made.status, StatusCode::OK, "{:?}", made.json());
    assert!(made.json()["files"].as_i64().unwrap() >= 1);
    // A second backup sends only what changed and the oldest beyond `keep` goes.
    for _ in 0..2 {
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        h.call("POST", "/v1/backups", Some(&token), None).await;
    }
    let listed = h
        .call("GET", "/v1/backups", Some(&token), None)
        .await
        .json();
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");

    let fresh = Harness::new().await;
    let config: anlg_server_protocol::BackupSettings = serde_json::from_value(json!({
        "enabled": true, "endpoint": format!("file://{}", target.path().display()),
        "bucket": "librelog", "keep": 2, "region": null, "prefix": null,
        "accessKeyId": null, "lastBackupAt": null, "lastError": null,
    }))
    .unwrap();
    let id = crate::backup::latest(&config, None).await.unwrap();
    crate::backup::restore(&fresh.state, &config, &id)
        .await
        .unwrap();
    let spaces = fresh
        .call("GET", "/v1/spaces", Some(&token), None)
        .await
        .json();
    assert_eq!(spaces[0]["id"], space.as_str());
    let downloaded = fresh
        .send(
            Request::get(format!("/v1/files/{file}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(downloaded.body, b"hello backup");
    // Restoring twice is refused: the server is no longer empty.
    assert!(
        crate::backup::restore(&fresh.state, &config, &id)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_recording_opens_by_link_and_a_publication_narrows_to_a_space() {
    let h = Harness::new().await;
    let token = h.owner().await;
    let file = h.upload(&token, "audio", "audio/wav", b"ola mundo").await;
    let settings =
        |body: serde_json::Value| h.call("PATCH", "/v1/settings", Some(&token), Some(body));

    settings(json!({ "publicUrl": "https://notes.example.com" })).await;
    let link_path = format!("/v1/files/{file}/link");
    let link = h.call("GET", &link_path, Some(&token), None).await.json();
    let url = link["url"].as_str().unwrap();
    let path = url.strip_prefix("https://notes.example.com").unwrap();
    let opened = h.call("GET", path, None, None).await;
    assert_eq!(opened.body, b"ola mundo");

    let space = h
        .call(
            "POST",
            "/v1/spaces",
            Some(&token),
            Some(json!({ "name": "Equipe", "encrypted": false })),
        )
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let created = h
        .call(
            "POST",
            "/v1/publications",
            Some(&token),
            Some(json!({
                "kind": "audio", "name": "a.wav", "mime": "audio/wav",
                "enrich": false, "sourceFileId": file,
            })),
        )
        .await
        .json();
    let publication = format!(
        "/v1/publications/{}",
        created["publication"]["id"].as_str().unwrap()
    );
    let update = |body: serde_json::Value| h.call("PATCH", &publication, Some(&token), Some(body));
    assert_eq!(
        update(json!({ "audience": "members" })).await.status,
        StatusCode::BAD_REQUEST
    );
    let narrowed =
        update(json!({ "audience": "members", "spaceId": space, "password": "x" })).await;
    assert_eq!(narrowed.json()["spaceId"], space);
    assert_eq!(narrowed.json()["hasPassword"], true);
    let cleared = update(json!({ "password": null })).await.json();
    assert_eq!(cleared["hasPassword"], false);
    assert_eq!(cleared["audience"], "members");

    let cleared = settings(json!({ "publicUrl": null })).await.json();
    assert_eq!(cleared["publicUrl"], serde_json::Value::Null);
}

#[tokio::test]
async fn a_personal_space_takes_nobody_and_a_team_hears_its_meetings() {
    let h = Harness::new().await;
    let owner = h.owner().await;
    let personal = h.new_space(&owner, "Pessoal", false).await;
    let refused = h
        .call(
            "POST",
            &format!("/v1/spaces/{personal}/invitations"),
            Some(&owner),
            Some(json!({ "role": "editor" })),
        )
        .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);

    let team = h.space(&owner, "Acme").await;
    let space = h
        .call("GET", &format!("/v1/spaces/{team}"), Some(&owner), None)
        .await
        .json();
    assert_eq!(space["team"], true);
    assert_eq!(space["uploadRecordings"], true);
    let code = h
        .call(
            "POST",
            "/v1/pairing-codes",
            Some(&owner),
            Some(json!({ "newUser": { "role": "member" } })),
        )
        .await
        .json()["code"]
        .as_str()
        .unwrap()
        .to_string();
    let member = h
        .call(
            "POST",
            "/v1/pair",
            None,
            Some(
                json!({ "code": code, "deviceName": "PC", "platform": "linux", "userName": "Bia" }),
            ),
        )
        .await
        .json()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let invitation = h
        .call(
            "POST",
            &format!("/v1/spaces/{team}/invitations"),
            Some(&owner),
            Some(json!({ "role": "editor" })),
        )
        .await
        .json();
    h.call(
        "POST",
        "/v1/invitations/accept",
        Some(&member),
        Some(json!({ "token": invitation["token"] })),
    )
    .await;

    // One recording of a team note, one loose capture sent to the team space,
    // one recording of a personal note.
    let mut ids = Vec::new();
    for (space, kind, parent) in [
        (&team, "audio", json!("s1")),
        (&team, "capture", Value::Null),
        (&personal, "audio", json!("s2")),
    ] {
        let id = h
            .call(
                "POST",
                "/v1/files",
                Some(&owner),
                Some(json!({
                    "spaceId": space, "kind": kind, "name": "a.mp3", "mime": "audio/mpeg",
                    "sizeBytes": 3, "encrypted": false, "parentId": parent,
                })),
            )
            .await
            .json()["id"]
            .as_str()
            .unwrap()
            .to_string();
        sqlx::query("UPDATE files SET status = 'ready' WHERE id = $1")
            .bind(&id)
            .execute(h.state.db.pool())
            .await
            .unwrap();
        ids.push(id);
    }
    let mut seen = Vec::new();
    for id in &ids {
        seen.push(
            h.call("GET", &format!("/v1/files/{id}"), Some(&member), None)
                .await
                .status
                != StatusCode::NOT_FOUND,
        );
    }
    assert_eq!(seen, [true, false, false]);
    let listed = h
        .call(
            "GET",
            &format!("/v1/files?space_id={team}&parent_id=s1"),
            Some(&member),
            None,
        )
        .await
        .json();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    let listed = h
        .call(
            "GET",
            &format!("/v1/files?space_id={personal}&parent_id=s2"),
            Some(&member),
            None,
        )
        .await
        .json();
    assert_eq!(listed.as_array().unwrap().len(), 0);
    // Hearing a colleague's meeting does not let anyone publish it.
    let published = h
        .call(
            "POST",
            "/v1/publications",
            Some(&member),
            Some(json!({
                "kind": "audio", "name": "a.mp3", "mime": "audio/mpeg", "enrich": false,
                "audience": "anyone", "sourceFileId": ids[0],
            })),
        )
        .await;
    assert_eq!(published.status, StatusCode::NOT_FOUND);
}
