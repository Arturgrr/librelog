use std::sync::Arc;

use anlg_server_core::engine::{EngineRouter, fake::FakeEngine};
use anlg_server_core::mailer::Mailer;
use anlg_server_core::{AppState, Parts, blob, config, db};
use anlg_server_protocol::ServerKind;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tower::ServiceExt;

use crate::account;

#[derive(Default)]
struct Inbox(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl Mailer for Inbox {
    async fn send(&self, _to: &str, _subject: &str, body: &str) -> Result<(), String> {
        self.0.lock().await.push(body.to_string());
        Ok(())
    }
}

async fn app() -> (axum::Router, AppState, Arc<Inbox>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = db::Db::connect(&format!(
        "sqlite://{}",
        dir.path().join("cloud.db").display()
    ))
    .await
    .unwrap();
    let inbox = Arc::new(Inbox::default());
    let state = AppState::new(Parts {
        db,
        blobs: blob::Blobs::memory(),
        config: config::Config::for_tests(ServerKind::Cloud, dir.path().to_path_buf()),
        policy: Arc::new(crate::policy::Cloud {
            blocklist: Default::default(),
            data_region: "Brazil".into(),
        }),
        engine: EngineRouter::new(Some(Arc::new(FakeEngine)), None),
        mailer: Some(inbox.clone()),
    });
    let cloud = account::Cloud {
        state: state.clone(),
        config: account::CloudConfig {
            billing: crate::billing::BillingConfig {
                asaas_webhook_token: Some("asaas-secret".into()),
                price_personal_cents: Some(2990),
                price_team_cents: Some(9990),
                grace_days: 7,
                currency: "BRL".into(),
                ..Default::default()
            },
            links_host: "links.test".into(),
            ..Default::default()
        },
    };
    let router = anlg_server_core::router(state.clone()).merge(account::router(cloud));
    (router, state, inbox, dir)
}

async fn call(
    app: &axum::Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn sign_in(
    app: &axum::Router,
    inbox: &Inbox,
    email: &str,
    device: &str,
) -> (StatusCode, Value) {
    let (status, _) = call(
        app,
        "POST",
        "/v1/cloud/login",
        None,
        json!({ "email": email }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let mail = inbox.0.lock().await.last().cloned().unwrap();
    let code: String = mail
        .split_whitespace()
        .find(|w| {
            w.trim_end_matches('.').len() == 6
                && w.trim_end_matches('.').chars().all(|c| c.is_ascii_digit())
        })
        .unwrap()
        .trim_end_matches('.')
        .to_string();
    call(
        app,
        "POST",
        "/v1/cloud/login/verify",
        None,
        json!({ "email": email, "code": code, "deviceName": device, "platform": "macos" }),
    )
    .await
}

#[tokio::test]
async fn an_account_without_a_plan_only_signs_in_and_subscribes() {
    let (app, _state, inbox, _dir) = app().await;
    let (status, first) = sign_in(&app, &inbox, "Ana@Example.com", "Mac").await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_eq!(first["server"]["kind"], "cloud");
    assert_eq!(first["server"]["e2eeDefault"], false);
    let token = first["token"].as_str().unwrap();

    let (_, sub) = call(
        &app,
        "GET",
        "/v1/cloud/subscription",
        Some(token),
        Value::Null,
    )
    .await;
    assert_eq!(sub["plan"], Value::Null);
    assert_eq!(sub["access"], "none");
    assert_eq!(sub["usage"]["devices"], 1);
    let (_, plans) = call(&app, "GET", "/v1/cloud/plans", None, Value::Null).await;
    assert_eq!(plans.as_array().unwrap().len(), 2);
    assert_eq!(plans[0]["priceCents"], 2990);

    let (status, refused) = call(
        &app,
        "POST",
        "/v1/spaces",
        Some(token),
        json!({ "name": "x" }),
    )
    .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{refused:?}");
    assert_eq!(refused["error"]["code"], "subscription_required");

    assert_eq!(
        sign_in(&app, &inbox, "ana@example.com", "iPad").await.0,
        StatusCode::OK
    );
    let (status, third) = sign_in(&app, &inbox, "ana@example.com", "PC").await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{third:?}");
}

#[tokio::test]
async fn a_wrong_code_counts_and_five_misses_end_it() {
    let (app, _state, _inbox, _dir) = app().await;
    call(
        &app,
        "POST",
        "/v1/cloud/login",
        None,
        json!({ "email": "bia@example.com" }),
    )
    .await;
    for _ in 0..6 {
        let (status, _) = call(
            &app,
            "POST",
            "/v1/cloud/login/verify",
            None,
            json!({ "email": "bia@example.com", "code": "000000x", "deviceName": "Mac", "platform": "macos" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

async fn asaas(app: &axum::Router, token: &str, event: Value) -> StatusCode {
    app.clone()
        .oneshot(
            Request::post("/v1/cloud/asaas")
                .header(header::CONTENT_TYPE, "application/json")
                .header("asaas-access-token", token)
                .body(Body::from(event.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn asaas_payments_open_the_plan_and_a_failed_one_leaves_reading_only() {
    let (app, state, inbox, _dir) = app().await;
    let (_, first) = sign_in(&app, &inbox, "caio@example.com", "Mac").await;
    let token = first["token"].as_str().unwrap().to_string();
    let user_id = first["user"]["id"].as_str().unwrap().to_string();
    sqlx::query(
        "INSERT INTO subscriptions (user_id, plan, status, customer_id, subscription_id, updated_at)
         VALUES ($1, 'team', 'pending', 'cus_1', 'sub_1', 0)",
    )
    .bind(&user_id)
    .execute(state.db.pool())
    .await
    .unwrap();

    let paid = json!({ "event": "PAYMENT_RECEIVED",
        "payment": { "id": "pay_1", "subscription": "sub_1", "dueDate": "2026-12-21" } });
    assert_eq!(
        asaas(&app, "wrong", paid.clone()).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(asaas(&app, "asaas-secret", paid).await, StatusCode::OK);
    assert_eq!(
        crate::policy::plan(&state, &user_id).await.unwrap(),
        Some(anlg_server_protocol::Plan::Team)
    );
    let (_, sub) = call(
        &app,
        "GET",
        "/v1/cloud/subscription",
        Some(&token),
        Value::Null,
    )
    .await;
    assert_eq!(sub["plan"], "team");
    assert_eq!(sub["access"], "full");
    assert_eq!(sub["limits"]["customDomain"], true);
    let (status, space) = call(
        &app,
        "POST",
        "/v1/spaces",
        Some(&token),
        json!({ "name": "Equipe" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{space:?}");

    let (status, domain) = call(
        &app,
        "PUT",
        "/v1/cloud/domain",
        Some(&token),
        json!({ "domain": "Links.Caio.com.", "brandColor": "#123abc" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{domain:?}");
    assert_eq!(domain["domain"], "links.caio.com");

    // Extra minutes count once paid.
    sqlx::query(
        "INSERT INTO minute_purchases (id, user_id, pack_id, minutes, month, status, created_at)
         VALUES ('buy1', $1, 'minutes-60', 60, '0', 'pending', 0)",
    )
    .bind(&user_id)
    .execute(state.db.pool())
    .await
    .unwrap();
    asaas(
        &app,
        "asaas-secret",
        json!({ "event": "PAYMENT_CONFIRMED", "payment": { "id": "pay_2", "externalReference": "minutes:buy1" } }),
    )
    .await;
    assert_eq!(
        crate::policy::extra_minutes(&state, &user_id)
            .await
            .unwrap(),
        60
    );

    // A failed payment: reading and downloading go on, changes stop, and an e-mail says why.
    asaas(
        &app,
        "asaas-secret",
        json!({ "event": "PAYMENT_OVERDUE", "payment": { "id": "pay_3", "subscription": "sub_1" } }),
    )
    .await;
    let (_, sub) = call(
        &app,
        "GET",
        "/v1/cloud/subscription",
        Some(&token),
        Value::Null,
    )
    .await;
    assert_eq!(sub["access"], "read_only");
    assert!(sub["graceUntil"].as_i64().is_some());
    assert!(inbox.0.lock().await.last().unwrap().contains("7 days"));
    let (status, _) = call(&app, "GET", "/v1/spaces", Some(&token), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "POST",
        "/v1/spaces",
        Some(&token),
        json!({ "name": "x" }),
    )
    .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);

    // Cancelling keeps what was paid, then leaves the same days to take the data out.
    asaas(
        &app,
        "asaas-secret",
        json!({ "event": "PAYMENT_CONFIRMED", "payment": { "id": "pay_3", "subscription": "sub_1", "dueDate": "2020-01-01" } }),
    )
    .await;
    asaas(
        &app,
        "asaas-secret",
        json!({ "event": "SUBSCRIPTION_DELETED", "subscription": { "id": "sub_1" } }),
    )
    .await;
    let (_, sub) = call(
        &app,
        "GET",
        "/v1/cloud/subscription",
        Some(&token),
        Value::Null,
    )
    .await;
    assert_eq!(sub["status"], "canceled");
    let (end, grace) = (&sub["currentPeriodEnd"], &sub["graceUntil"]);
    assert_eq!(
        grace.as_i64().unwrap() - end.as_i64().unwrap(),
        7 * 24 * 60 * 60 * 1000
    );
}

#[tokio::test]
async fn the_team_plan_covers_its_members_only_in_the_team() {
    let (app, state, inbox, _dir) = app().await;
    let (_, boss) = sign_in(&app, &inbox, "dona@example.com", "Mac").await;
    let boss_token = boss["token"].as_str().unwrap().to_string();
    let boss_id = boss["user"]["id"].as_str().unwrap().to_string();
    sqlx::query(
        "INSERT INTO subscriptions (user_id, plan, status, customer_id, subscription_id, updated_at)
         VALUES ($1, 'team', 'active', 'cus_9', 'sub_9', 0)",
    )
    .bind(&boss_id)
    .execute(state.db.pool())
    .await
    .unwrap();
    let (_, team) = call(
        &app,
        "POST",
        "/v1/spaces",
        Some(&boss_token),
        json!({ "name": "Acme", "team": true }),
    )
    .await;
    let team = team["id"].as_str().unwrap().to_string();
    let (status, invitation) = call(
        &app,
        "POST",
        &format!("/v1/spaces/{team}/invitations"),
        Some(&boss_token),
        json!({ "role": "editor", "email": "eva@example.com" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{invitation:?}");
    let accept = json!({ "token": invitation["token"] });

    // The invitation is Eva's: someone else trying it does not use it up.
    let (_, other) = sign_in(&app, &inbox, "otto@example.com", "PC").await;
    let (status, _) = call(
        &app,
        "POST",
        "/v1/invitations/accept",
        other["token"].as_str(),
        accept.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, eva) = sign_in(&app, &inbox, "eva@example.com", "PC").await;
    let eva_token = eva["token"].as_str().unwrap().to_string();
    let eva_id = eva["user"]["id"].as_str().unwrap().to_string();
    let (status, joined) = call(
        &app,
        "POST",
        "/v1/invitations/accept",
        Some(&eva_token),
        accept,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{joined:?}");
    let (_, sub) = call(
        &app,
        "GET",
        "/v1/cloud/subscription",
        Some(&eva_token),
        Value::Null,
    )
    .await;
    assert_eq!(sub["access"], "full");
    assert_eq!(sub["coveredBy"], "dona");
    let (status, _) = call(
        &app,
        "POST",
        &format!("/v1/spaces/{team}/changes"),
        Some(&eva_token),
        json!({ "baseSeq": 0, "changes": [] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Her own notes are not on the company's bill.
    let (status, _) = call(
        &app,
        "POST",
        "/v1/spaces",
        Some(&eva_token),
        json!({ "name": "Pessoal" }),
    )
    .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);

    // What she uses counts for the team.
    sqlx::query(
        "INSERT INTO files (id, user_id, kind, name, mime, size_bytes, encrypted, status, part_size, created_at)
         VALUES ('f1', $1, 'audio', 'a', 'audio/mpeg', 1234, 0, 'ready', 1, 0)",
    )
    .bind(&eva_id)
    .execute(state.db.pool())
    .await
    .unwrap();
    assert_eq!(
        crate::policy::usage(&state, &boss_id)
            .await
            .unwrap()
            .storage_bytes,
        1234
    );

    // Out of the team, out of its plan.
    call(
        &app,
        "DELETE",
        &format!("/v1/spaces/{team}/members/{eva_id}"),
        Some(&boss_token),
        Value::Null,
    )
    .await;
    let (status, _) = call(&app, "GET", "/v1/spaces", Some(&eva_token), Value::Null).await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);
}
