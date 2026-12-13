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

use crate::account::{self, verify_stripe_signature};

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
            stripe_webhook_secret: Some("whsec_test".into()),
            stripe_price_personal: Some("price_personal".into()),
            stripe_price_team: Some("price_team".into()),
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
async fn signing_in_by_email_creates_a_free_account_limited_to_two_devices() {
    let (app, _state, inbox, _dir) = app().await;
    let (status, first) = sign_in(&app, &inbox, "Ana@Example.com", "Mac").await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_eq!(first["server"]["kind"], "cloud");
    assert_eq!(first["server"]["e2eeDefault"], true);
    let token = first["token"].as_str().unwrap();

    let (_, sub) = call(
        &app,
        "GET",
        "/v1/cloud/subscription",
        Some(token),
        Value::Null,
    )
    .await;
    assert_eq!(sub["plan"], "free");
    assert_eq!(sub["usage"]["devices"], 1);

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

#[tokio::test]
async fn a_paid_subscription_from_stripe_raises_the_limits() {
    let (app, state, inbox, _dir) = app().await;
    let (_, first) = sign_in(&app, &inbox, "caio@example.com", "Mac").await;
    let token = first["token"].as_str().unwrap().to_string();
    let user_id = first["user"]["id"].as_str().unwrap().to_string();

    let event = json!({
        "type": "customer.subscription.updated",
        "data": { "object": {
            "id": "sub_1", "customer": "cus_1", "status": "active",
            "cancel_at_period_end": false, "current_period_end": 1_900_000_000,
            "metadata": { "user_id": user_id },
            "items": { "data": [{ "price": { "id": "price_team" } }] },
        }},
    })
    .to_string();
    let now = anlg_server_core::util::now_ms() / 1000;
    let signature = anlg_server_core::util::hex(&anlg_server_core::util::hmac_sha256(
        b"whsec_test",
        format!("{now}.{event}").as_bytes(),
    ));
    let send = |signature: String| {
        app.clone().oneshot(
            Request::post("/v1/cloud/stripe")
                .header("stripe-signature", format!("t={now},v1={signature}"))
                .body(Body::from(event.clone()))
                .unwrap(),
        )
    };
    assert_eq!(
        send("bad".into()).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(send(signature).await.unwrap().status(), StatusCode::OK);

    assert_eq!(
        crate::policy::plan(&state, &user_id).await.unwrap(),
        anlg_server_protocol::Plan::Team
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
    assert_eq!(sub["limits"]["customDomain"], true);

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
    assert_eq!(domain["verified"], false);
}

#[test]
fn stripe_signatures_expire_after_five_minutes() {
    let payload = b"{}";
    let signature =
        anlg_server_core::util::hex(&anlg_server_core::util::hmac_sha256(b"s", b"100.{}"));
    let header = format!("t=100,v1={signature}");
    assert!(verify_stripe_signature("s", &header, payload, 200));
    assert!(!verify_stripe_signature("s", &header, payload, 1000));
    assert!(!verify_stripe_signature("other", &header, payload, 200));
}
