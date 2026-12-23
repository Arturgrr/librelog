//! The app's API, assembled from one router per area.

use axum::Router;
use axum::extract::DefaultBodyLimit;
use tower_http::trace::TraceLayer;

use crate::AppState;

pub mod annotations;
pub mod devices;
pub mod events;
pub mod files;
pub mod info;
pub mod integrations;
pub mod jobs;
pub mod openai;
pub mod spaces;
pub mod sync;

/// Upload parts are 8 MB; transcriptions sent the OpenAI way come whole.
const BODY_LIMIT: usize = 16 * 1024 * 1024;
const AUDIO_LIMIT: usize = 1024 * 1024 * 1024;

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .merge(info::router())
        .merge(devices::router())
        .merge(spaces::router())
        .merge(sync::router())
        .merge(files::router())
        .merge(jobs::router())
        .merge(events::router())
        .merge(integrations::router())
        .merge(crate::publish::router())
        .merge(annotations::router())
        .merge(crate::backup::router())
        .merge(crate::mcp::router(state.clone()))
        .layer(DefaultBodyLimit::max(BODY_LIMIT));
    let openai = openai::router().layer(DefaultBodyLimit::max(AUDIO_LIMIT));
    Router::new()
        .merge(api)
        .merge(openai)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::policy::access_gate,
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
