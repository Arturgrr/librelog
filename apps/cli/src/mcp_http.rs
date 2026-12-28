//! `librelog mcp --http`: the same MCP server over streamable HTTP, for
//! clients that take a URL instead of a command. It only listens on
//! 127.0.0.1, asks for a bearer token, and answers no web page: a request
//! that names another host (DNS rebinding) or carries an `Origin` is refused.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use sha2::{Digest, Sha256};

use crate::{Error, Result};

pub const MCP_PATH: &str = "/mcp";
/// Names the connection, as `--connection` does over stdio.
pub const CONNECTION_HEADER: &str = "librelog-connection";
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// The port the app's own server takes unless told otherwise.
pub fn default_port() -> u16 {
    anlg_settings_core::setting("mcp_http_port")
        .default_value()
        .and_then(|port| port.as_u64())
        .and_then(|port| port.try_into().ok())
        .unwrap_or_default()
}

#[derive(Clone)]
struct Guard {
    port: u16,
    token: [u8; 32],
}

/// What the caller gets to reach the server, printed as one line of JSON.
#[derive(serde::Serialize)]
struct Listening<'a> {
    url: &'a str,
    /// Only when this run made it up.
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<&'a str>,
}

pub fn router<S>(
    port: u16,
    token: &str,
    server: impl Fn() -> S + Send + Sync + 'static,
) -> axum::Router
where
    S: rmcp::ServerHandler,
{
    let service = StreamableHttpService::new(
        move || Ok(server()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default().with_max_request_body_bytes(MAX_BODY_BYTES),
    );
    axum::Router::new().route_service(MCP_PATH, service).layer(
        axum::middleware::from_fn_with_state(
            Guard {
                port,
                token: Sha256::digest(token.as_bytes()).into(),
            },
            guard,
        ),
    )
}

async fn guard(State(guard): State<Guard>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let text = |name| {
        headers
            .get(name)
            .and_then(|value: &HeaderValue| value.to_str().ok())
    };
    let host = text(header::HOST).unwrap_or_default();
    if ![
        format!("127.0.0.1:{}", guard.port),
        format!("localhost:{}", guard.port),
    ]
    .iter()
    .any(|expected| expected.eq_ignore_ascii_case(host))
    {
        return refuse(
            StatusCode::FORBIDDEN,
            "Use http://127.0.0.1 to reach Librelog.",
        );
    }
    if headers.contains_key(header::ORIGIN) {
        return refuse(
            StatusCode::FORBIDDEN,
            "Web pages can't use Librelog's MCP server.",
        );
    }
    // Digests, so the time taken says nothing about how much was guessed.
    let authorized = text(header::AUTHORIZATION)
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|given| {
            let given: [u8; 32] = Sha256::digest(given.trim().as_bytes()).into();
            given
                .iter()
                .zip(guard.token)
                .fold(0u8, |difference, (a, b)| difference | (a ^ b))
                == 0
        });
    if !authorized {
        let mut response = refuse(
            StatusCode::UNAUTHORIZED,
            "Send the token from Librelog's settings as Authorization: Bearer <token>.",
        );
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return response;
    }
    next.run(request).await
}

fn refuse(status: StatusCode, message: &'static str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::json!({ "error": message }).to_string(),
    )
        .into_response()
}

/// Serves until interrupted, or until standard input closes when the app
/// runs it, so it never outlives the app.
pub async fn serve<S>(
    port: u16,
    token: Option<String>,
    until_stdin_closes: bool,
    server: impl Fn() -> S + Send + Sync + 'static,
) -> Result<()>
where
    S: rmcp::ServerHandler,
{
    let failed = |error: std::io::Error| {
        Error::operation(
            "start the MCP server over HTTP",
            format!("port {port}: {error}"),
        )
    };
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let given = token
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty());
    let made_up = given.is_none().then(|| {
        format!(
            "llm_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    });
    let token = given.as_deref().or(made_up.as_deref()).unwrap_or_default();
    let router = router(port, token, server);
    let url = format!("http://127.0.0.1:{port}{MCP_PATH}");
    println!(
        "{}",
        serde_json::to_string(&Listening {
            url: &url,
            token: made_up.as_deref(),
        })
        .unwrap_or_default()
    );
    let stopped = async move {
        if until_stdin_closes {
            use tokio::io::AsyncReadExt;
            let mut stdin = tokio::io::stdin();
            let mut ignored = [0u8; 64];
            while matches!(stdin.read(&mut ignored).await, Ok(read) if read > 0) {}
        } else {
            let _ = tokio::signal::ctrl_c().await;
        }
    };
    // Open event streams would hold a graceful shutdown for ever.
    tokio::select! {
        served = async { axum::serve(listener, router).await } => {
            served.map_err(failed)
        }
        () = stopped => Ok(()),
    }
}
