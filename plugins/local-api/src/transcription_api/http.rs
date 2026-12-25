use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Multipart, Path as AxumPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde_json::json;
use tokio::sync::Semaphore;

use super::bridge::{Backend, Hold};
use super::clips::{self, ClipError};
use super::format::{self, Transcript};
use super::request::{self, Upload};
use super::{
    API_VERSION, AnnotationRequest, AnnotationRequestState, AppControlAction, AppControlOutcome,
    AppControlRequest, DictationControlAction, DictationControlOutcome, DictationControlRequest,
    MeetingStatus, TranscriptionApiJob, TranscriptionApiJobOutcome, TranscriptionApiProcessing,
    token,
};

pub(crate) const TRANSCRIPTIONS_PATH: &str = "/v1/audio/transcriptions";
pub(crate) const MODELS_PATH: &str = "/v1/models";
pub(crate) const HEALTH_PATH: &str = "/v1/health";
pub(crate) const DICTATION_STATUS_PATH: &str = "/v1/dictation/status";
pub(crate) const SETTINGS_CHANGED_PATH: &str = "/v1/settings/changed";
pub(crate) const DATA_CHANGED_PATH: &str = "/v1/data/changed";
pub(crate) const TEXT_PROCESS_PATH: &str = "/v1/text/process";
pub(crate) const MEETING_STATUS_PATH: &str = "/v1/meeting/status";
pub(crate) const MEETING_EVENTS_PATH: &str = "/v1/meeting/events";
pub(crate) const ANNOTATION_REQUESTS_PATH: &str = "/v1/annotations/requests";
/// What an agent may write to the person, in characters: it is read in a
/// notification.
const MAX_REQUEST_CHARS: usize = 500;
const MAX_FROM_CHARS: usize = 60;
/// The longest one look at a request waits for it to be over; under the
/// quick timeout of the CLI.
const MAX_REQUEST_WAIT_SECS: u64 = 25;
/// The most text one request may process, in characters.
const MAX_PROCESS_TEXT_CHARS: usize = 20_000;

/// The most settings one `settings/changed` request names.
const MAX_CHANGED_SETTINGS: usize = 32;

/// The multipart envelope around the file may add this much to the upload.
pub(crate) const FORM_OVERHEAD_BYTES: usize = 64 * 1024;
/// The most any request but an upload may send.
const MAX_BODY_BYTES: usize = 64 * 1024;
/// An upload still arriving after this is refused, so a slow sender can't
/// keep its place in the queue.
#[cfg(not(test))]
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);
#[cfg(test)]
const UPLOAD_TIMEOUT: Duration = Duration::from_millis(500);
/// Requests that may wait while one transcribes; more get 429.
const MAX_WAITING: usize = 4;

/// An error in OpenAI's shape: `{"error": {"message", "type", "param", "code"}}`.
#[derive(Debug)]
pub(crate) struct ApiError {
    pub status: StatusCode,
    pub message: String,
    pub code: &'static str,
    pub param: Option<String>,
}

impl ApiError {
    pub(crate) fn invalid(message: impl Into<String>, param: Option<&str>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
            code: "invalid_request",
            param: param.map(str::to_string),
        }
    }

    pub(crate) fn too_large() -> Self {
        Self {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            message: "The upload is larger than the limit set in Librelog.".into(),
            code: "file_too_large",
            param: Some("file".into()),
        }
    }

    pub(crate) fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
            code: "internal_error",
            param: None,
        }
    }

    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            code,
            param: None,
        }
    }

    /// A failure the app reported for a job.
    fn from_job(code: &str, message: String) -> Self {
        let (status, code) = match code {
            "no_local_model" => (StatusCode::SERVICE_UNAVAILABLE, "no_local_model"),
            "model_unavailable" => (StatusCode::SERVICE_UNAVAILABLE, "model_unavailable"),
            "unsupported_audio" => (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_audio"),
            "timeout" => (StatusCode::GATEWAY_TIMEOUT, "timeout"),
            "unavailable" => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "transcription_failed"),
        };
        Self::new(status, code, message)
    }

    /// A dictation command the app could not carry out.
    fn from_control(code: &str, message: String) -> Self {
        let (status, code) = match code {
            "dictation_off" => (StatusCode::CONFLICT, "dictation_off"),
            "not_ready" => (StatusCode::CONFLICT, "not_ready"),
            "busy" => (StatusCode::CONFLICT, "busy"),
            "cancelled" => (StatusCode::CONFLICT, "cancelled"),
            "not_found" => (StatusCode::NOT_FOUND, "not_found"),
            "turned_off" => (StatusCode::CONFLICT, "turned_off"),
            "no_speech" => (StatusCode::UNPROCESSABLE_ENTITY, "no_speech"),
            "timeout" => (StatusCode::GATEWAY_TIMEOUT, "timeout"),
            "unavailable" => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "dictation_failed"),
        };
        Self::new(status, code, message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let kind = match self.status.as_u16() {
            401 => "authentication_error",
            403 => "permission_error",
            429 => "rate_limit_error",
            400..=499 => "invalid_request_error",
            _ => "server_error",
        };
        let mut response = (
            self.status,
            Json(json!({
                "error": {
                    "message": self.message,
                    "type": kind,
                    "param": self.param,
                    "code": self.code,
                }
            })),
        )
            .into_response();
        match self.status {
            StatusCode::UNAUTHORIZED => {
                response
                    .headers_mut()
                    .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            }
            StatusCode::TOO_MANY_REQUESTS => {
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
            }
            _ => {}
        }
        response
    }
}

/// One transcription at a time, with a few more waiting their turn, so the
/// API never runs the model twice at once beside dictation and meetings.
pub(crate) struct Queue {
    admitted: AtomicUsize,
    running: Arc<Semaphore>,
}

pub(crate) struct Ticket {
    queue: Arc<Queue>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.queue.admitted.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Queue {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            admitted: AtomicUsize::new(0),
            running: Arc::new(Semaphore::new(1)),
        })
    }

    fn admit(self: &Arc<Self>) -> Option<Ticket> {
        self.admitted
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |admitted| {
                (admitted < 1 + MAX_WAITING).then_some(admitted + 1)
            })
            .ok()
            .map(|_| Ticket {
                queue: Arc::clone(self),
            })
    }

    fn admitted(&self) -> usize {
        self.admitted.load(Ordering::Acquire)
    }
}

/// The settings a running server follows as they change.
#[derive(Debug, Default, Clone)]
pub(crate) struct Policy {
    pub max_upload_bytes: usize,
    pub allowed_origins: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct ApiState {
    pub backend: Arc<dyn Backend>,
    pub token: Arc<RwLock<String>>,
    pub port: u16,
    pub policy: Arc<RwLock<Policy>>,
    pub queue: Arc<Queue>,
    /// Kept by every job until the app lets go of its file.
    pub uploads: Arc<tempfile::TempDir>,
    pub meeting: tokio::sync::watch::Receiver<MeetingStatus>,
    /// Changes when the server stops, which ends every event stream: a
    /// graceful shutdown would otherwise wait on them forever.
    pub stopping: tokio::sync::watch::Receiver<()>,
}

impl ApiState {
    fn policy(&self) -> Policy {
        self.policy
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

pub(crate) fn router(state: ApiState) -> Router {
    Router::new()
        .route(HEALTH_PATH, get(health))
        .route(MODELS_PATH, get(models))
        .route(
            TRANSCRIPTIONS_PATH,
            post(transcribe).layer(DefaultBodyLimit::disable()),
        )
        .route(TEXT_PROCESS_PATH, post(process_text))
        .route(DICTATION_STATUS_PATH, get(dictation_status))
        .route(MEETING_STATUS_PATH, get(meeting_status))
        .route(MEETING_EVENTS_PATH, get(meeting_events))
        .route(
            "/v1/dictation/start",
            post(|state: State<ApiState>, body: Bytes| {
                dictation(state, DictationControlAction::Start, body)
            }),
        )
        .route(
            "/v1/dictation/stop",
            post(|state: State<ApiState>, body: Bytes| {
                dictation(state, DictationControlAction::Stop, body)
            }),
        )
        .route(
            "/v1/dictation/toggle",
            post(|state: State<ApiState>, body: Bytes| {
                dictation(state, DictationControlAction::Toggle, body)
            }),
        )
        .route(
            "/v1/dictation/cancel",
            post(|state: State<ApiState>, body: Bytes| {
                dictation(state, DictationControlAction::Cancel, body)
            }),
        )
        .route("/v1/meeting/{action}", post(meeting_control))
        .route("/v1/meetings/{id}/clips", post(meeting_clips))
        .route("/v1/app/{action}", post(app_action))
        .route(SETTINGS_CHANGED_PATH, post(settings_changed))
        .route(DATA_CHANGED_PATH, post(data_changed))
        .route(ANNOTATION_REQUESTS_PATH, post(request_annotation))
        .route(
            &format!("{ANNOTATION_REQUESTS_PATH}/{{id}}"),
            get(annotation_request),
        )
        .fallback(|| async {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "There is no such endpoint.",
            )
        })
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(axum::middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

fn origin_allowed(state: &ApiState, origin: &str) -> bool {
    state
        .policy()
        .allowed_origins
        .iter()
        .any(|allowed| allowed.trim_end_matches('/').eq_ignore_ascii_case(origin))
}

/// Checks run before any route: the `Host` must name this server, so a web
/// page can't reach it through DNS rebinding; a browser request must come
/// from an allowed origin; and the bearer token must match.
async fn guard(State(state): State<ApiState>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let port = state.port;
    if ![format!("127.0.0.1:{port}"), format!("localhost:{port}")]
        .iter()
        .any(|expected| expected.eq_ignore_ascii_case(host))
    {
        return secure(
            ApiError::new(
                StatusCode::FORBIDDEN,
                "invalid_host",
                "Use http://127.0.0.1 to reach this API.",
            )
            .into_response(),
        );
    }

    let origin = match headers.get(header::ORIGIN).map(|value| value.to_str()) {
        None => None,
        Some(Ok(origin)) if origin_allowed(&state, origin) => Some(origin.to_string()),
        Some(_) => {
            return secure(
                ApiError::new(
                    StatusCode::FORBIDDEN,
                    "origin_not_allowed",
                    "Web pages can only use this API from an origin allowed in Librelog.",
                )
                .into_response(),
            );
        }
    };
    if request.method() == Method::OPTIONS {
        let mut response = StatusCode::NO_CONTENT.into_response();
        if let Some(origin) = &origin {
            allow_origin(response.headers_mut(), origin);
        }
        return secure(response);
    }

    let authorized = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|given| {
            let expected = state
                .token
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            token::matches(&expected, given.trim())
        });
    let mut response = if authorized {
        next.run(request).await
    } else {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "invalid_api_key",
            "Send the token from Librelog's settings as Authorization: Bearer <token>.",
        )
        .into_response()
    };
    if let Some(origin) = &origin {
        allow_origin(response.headers_mut(), origin);
    }
    secure(response)
}

fn allow_origin(headers: &mut HeaderMap, origin: &str) {
    if let Ok(origin) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("authorization, content-type"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    }
}

fn secure(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn health(State(state): State<ApiState>) -> Json<serde_json::Value> {
    let model = state.backend.model();
    Json(json!({
        "status": "ok",
        "api_version": API_VERSION,
        "app_version": env!("CARGO_PKG_VERSION"),
        "model": model,
        "busy": state.queue.admitted() > 0,
        "queued": state.queue.admitted().saturating_sub(1),
    }))
}

async fn models(State(state): State<ApiState>) -> Json<serde_json::Value> {
    let data = state
        .backend
        .model()
        .map(|model| {
            vec![json!({
                "id": model.id,
                "object": "model",
                "created": 0,
                "owned_by": "librelog",
            })]
        })
        .unwrap_or_default();
    Json(json!({ "object": "list", "data": data }))
}

async fn transcribe(
    State(state): State<ApiState>,
    headers: HeaderMap,
    form: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> Result<Response, ApiError> {
    let max_upload_bytes = state.policy().max_upload_bytes;
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok());
    if declared.is_some_and(|length| length > max_upload_bytes + FORM_OVERHEAD_BYTES) {
        return Err(ApiError::too_large());
    }
    let form = form
        .map_err(|_| ApiError::invalid("Send the audio as multipart/form-data.", Some("file")))?;
    if state.backend.model().is_none() {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "no_local_model",
            "Choose an on-device transcription model in Librelog's settings.",
        ));
    }
    let Some(ticket) = state.queue.admit() else {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "queue_full",
            "Librelog is already transcribing other requests. Try again shortly.",
        ));
    };
    let Upload { file, params } = tokio::time::timeout(
        UPLOAD_TIMEOUT,
        request::read_upload(form, state.uploads.path(), max_upload_bytes),
    )
    .await
    .map_err(|_| {
        ApiError::new(
            StatusCode::REQUEST_TIMEOUT,
            "upload_timeout",
            "The upload took too long to arrive.",
        )
    })??;
    let audio_ms = audio_duration_ms(file.to_path_buf()).await?;

    let running = Arc::clone(&state.queue.running)
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal("the queue closed"))?;
    let file_path = file.to_string_lossy().into_owned();
    let hold: Hold = Box::new((ticket, running, file, Arc::clone(&state.uploads)));
    let outcome = state
        .backend
        .transcribe(
            TranscriptionApiJob {
                id: uuid::Uuid::new_v4().to_string(),
                file_path,
                language: params.language.clone(),
                processing: params.processing,
                text: None,
            },
            hold,
        )
        .await;
    match outcome {
        TranscriptionApiJobOutcome::Done {
            text,
            raw_text,
            words,
            language,
            model,
            processing_outcome,
            processing_reason,
        } => {
            let last_word_ms = words.iter().map(|word| word.end_ms).fold(0.0, f64::max);
            Ok(format::render(
                &params,
                &Transcript {
                    text,
                    raw_text,
                    words,
                    language: language.or(params.language.clone()),
                    model,
                    duration_ms: audio_ms.unwrap_or(last_word_ms),
                    processing: params.processing,
                    processing_outcome,
                    processing_reason,
                },
            ))
        }
        TranscriptionApiJobOutcome::Failed { code, message } => {
            Err(ApiError::from_job(&code, message))
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessTextBody {
    text: String,
    #[serde(default)]
    processing: Option<String>,
    #[serde(default)]
    language: Option<String>,
}

/// Runs a text through dictation's rules, or its rules and AI cleanup, as if
/// it had been dictated, and answers with the result. Nothing is typed,
/// copied or saved to History.
async fn process_text(
    State(state): State<ApiState>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let body: ProcessTextBody = serde_json::from_slice(&body).map_err(|_| {
        ApiError::invalid(
            r#"Send {"text": "...", "processing": "rules" or "cleanup"}."#,
            None,
        )
    })?;
    let processing = match body.processing.as_deref() {
        None | Some("rules") => TranscriptionApiProcessing::Rules,
        Some("cleanup") => TranscriptionApiProcessing::Cleanup,
        Some(_) => {
            return Err(ApiError::invalid(
                "processing must be rules or cleanup.",
                Some("processing"),
            ));
        }
    };
    let text = body.text.trim().to_string();
    if text.is_empty() {
        return Err(ApiError::invalid("text is empty.", Some("text")));
    }
    if text.chars().count() > MAX_PROCESS_TEXT_CHARS {
        return Err(ApiError::invalid(
            "text is longer than 20,000 characters.",
            Some("text"),
        ));
    }
    let Some(ticket) = state.queue.admit() else {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "queue_full",
            "Librelog is already busy with other requests. Try again shortly.",
        ));
    };
    let running = Arc::clone(&state.queue.running)
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal("the queue closed"))?;
    let hold: Hold = Box::new((ticket, running));
    let outcome = state
        .backend
        .transcribe(
            TranscriptionApiJob {
                id: uuid::Uuid::new_v4().to_string(),
                file_path: String::new(),
                language: body.language,
                processing,
                text: Some(text),
            },
            hold,
        )
        .await;
    match outcome {
        TranscriptionApiJobOutcome::Done {
            text,
            raw_text,
            processing_outcome,
            processing_reason,
            ..
        } => Ok(Json(json!({
            "text": text,
            "raw_text": raw_text,
            "processing": processing,
            "processing_outcome": processing_outcome,
            "processing_reason": processing_reason,
        }))),
        TranscriptionApiJobOutcome::Failed { code, message } => {
            Err(ApiError::from_job(&code, message))
        }
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DictationBody {
    #[serde(default)]
    print: bool,
    /// The microphone this one dictation records from, by name.
    #[serde(default)]
    microphone: Option<String>,
}

async fn dictation_status(
    State(state): State<ApiState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    control(&state, DictationControlAction::Status, false, None).await
}

async fn dictation(
    State(state): State<ApiState>,
    action: DictationControlAction,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let body: DictationBody = if body.iter().all(u8::is_ascii_whitespace) {
        DictationBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| {
            ApiError::invalid(
                r#"Send no body, or {"print": true} or {"microphone": "Name"} to start."#,
                None,
            )
        })?
    };
    if body.print && action != DictationControlAction::Start {
        return Err(ApiError::invalid(
            "print only applies to starting a dictation.",
            Some("print"),
        ));
    }
    let microphone = body
        .microphone
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    if microphone.is_some() && action != DictationControlAction::Start {
        return Err(ApiError::invalid(
            "microphone only applies to starting a dictation.",
            Some("microphone"),
        ));
    }
    control(&state, action, body.print, microphone).await
}

async fn control(
    state: &ApiState,
    action: DictationControlAction,
    print: bool,
    microphone: Option<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let outcome = state
        .backend
        .control(DictationControlRequest {
            id: uuid::Uuid::new_v4().to_string(),
            action,
            print,
            microphone,
        })
        .await;
    match outcome {
        DictationControlOutcome::Done { state, changed } => {
            Ok(Json(json!({ "changed": changed, "dictation": state })))
        }
        DictationControlOutcome::Printed {
            state,
            text,
            raw_text,
        } => Ok(Json(json!({
            "changed": true,
            "dictation": state,
            "text": text,
            "raw_text": raw_text,
        }))),
        DictationControlOutcome::Failed { code, message } => {
            Err(ApiError::from_control(&code, message))
        }
    }
}

/// Cuts parts out of a meeting's recording, for an agent to hear again what
/// the transcript is unsure of.
async fn meeting_clips(
    State(state): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ranges = clips::parse(&body)?;
    match state.backend.meeting_clips(id, ranges.clone()).await {
        Ok(cut) => Ok(Json(clips::answer(&ranges, &cut))),
        Err(ClipError::NoMeeting) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "There is no such meeting.",
        )),
        Err(ClipError::NoRecording) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no_recording",
            "This meeting has no recording on this computer.",
        )),
        Err(ClipError::Failed) => Err(ApiError::internal("The recording could not be read.")),
    }
}

async fn meeting_status(State(state): State<ApiState>) -> Json<serde_json::Value> {
    Json(json!({ "meeting": *state.meeting.borrow() }))
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AppControlBody {
    /// The note a started recording goes to; a new one when left out.
    #[serde(default)]
    session_id: Option<String>,
    /// Who asks, shown to the person.
    #[serde(default)]
    from: Option<String>,
}

const MAX_CONTROL_TEXT: usize = 200;

fn control_text(value: Option<String>, param: &str) -> Result<Option<String>, ApiError> {
    let value = value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > MAX_CONTROL_TEXT)
    {
        return Err(ApiError::invalid(
            format!("{param} has at most {MAX_CONTROL_TEXT} characters."),
            Some(param),
        ));
    }
    Ok(value)
}

/// Starts, stops, pauses or mutes the meeting recording, as the app's own
/// buttons do.
async fn meeting_control(
    State(state): State<ApiState>,
    AxumPath(action): AxumPath<String>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let action = match action.as_str() {
        "start" => AppControlAction::MeetingStart,
        "stop" => AppControlAction::MeetingStop,
        "toggle" => AppControlAction::MeetingToggle,
        "pause" => AppControlAction::MeetingPause,
        "resume" => AppControlAction::MeetingResume,
        "toggle-pause" => AppControlAction::MeetingTogglePause,
        "toggle-mute" => AppControlAction::MeetingToggleMute,
        "mute" => AppControlAction::MeetingMute,
        "unmute" => AppControlAction::MeetingUnmute,
        _ => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "There is no such endpoint.",
            ));
        }
    };
    app_control(state, action, body).await
}

async fn app_action(
    State(state): State<ApiState>,
    AxumPath(action): AxumPath<String>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let action = match action.as_str() {
        "show" => AppControlAction::Show,
        "new-note" => AppControlAction::NewNote,
        "annotate" => AppControlAction::Annotate,
        _ => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "There is no such endpoint.",
            ));
        }
    };
    app_control(state, action, body).await
}

async fn app_control(
    state: ApiState,
    action: AppControlAction,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let body: AppControlBody = if body.iter().all(u8::is_ascii_whitespace) {
        AppControlBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| {
            ApiError::invalid(
                r#"Send no body, or {"session_id": "…", "from": "…"}."#,
                None,
            )
        })?
    };
    let session_id = control_text(body.session_id, "session_id")?;
    if session_id.is_some() && action != AppControlAction::MeetingStart {
        return Err(ApiError::invalid(
            "session_id only applies to starting a recording.",
            Some("session_id"),
        ));
    }
    let outcome = state
        .backend
        .app_control(AppControlRequest {
            id: uuid::Uuid::new_v4().to_string(),
            action,
            session_id,
            from: control_text(body.from, "from")?,
        })
        .await;
    match outcome {
        AppControlOutcome::Done {
            changed,
            session_id,
        } => Ok(Json(
            json!({ "changed": changed, "session_id": session_id }),
        )),
        AppControlOutcome::Failed { code, message } => Err(ApiError::from_control(&code, message)),
    }
}

/// Server-sent events: a `status` event with the current status, then one
/// each time it changes. A caller that reads slowly skips to the latest.
async fn meeting_events(
    State(state): State<ApiState>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let first = state.meeting.borrow().clone();
    let changes = futures_util::stream::unfold(
        (state.meeting, state.stopping),
        |(mut meeting, mut stopping)| async move {
            tokio::select! {
                changed = meeting.changed() => changed.ok()?,
                _ = stopping.changed() => return None,
            }
            let status = meeting.borrow_and_update().clone();
            Some((status, (meeting, stopping)))
        },
    );
    let events = futures_util::stream::once(async { first })
        .chain(changes)
        .map(|status| {
            Ok(Event::default()
                .event("status")
                .json_data(json!({ "meeting": status }))
                .unwrap_or_default())
        });
    Sse::new(events).keep_alive(KeepAlive::default())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangedSettings {
    keys: Vec<String>,
}

fn setting_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Another process changed these settings in the database; the app reads
/// them again, since it only notices its own writes.
async fn settings_changed(
    State(state): State<ApiState>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ChangedSettings { keys } = serde_json::from_slice(&body)
        .map_err(|_| ApiError::invalid(r#"Send {"keys": ["setting_key"]}."#, Some("keys")))?;
    if keys.is_empty()
        || keys.len() > MAX_CHANGED_SETTINGS
        || !keys.iter().all(|key| setting_key(key))
    {
        return Err(ApiError::invalid(
            format!("Name 1 to {MAX_CHANGED_SETTINGS} settings by their keys."),
            Some("keys"),
        ));
    }
    state.backend.settings_changed(keys.clone());
    Ok(Json(json!({ "keys": keys })))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangedData {
    tables: Vec<String>,
}

/// Another process wrote these tables (the CLI's note commands); the app
/// refreshes what it shows from them.
async fn data_changed(
    State(state): State<ApiState>,
    body: Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ChangedData { tables } = serde_json::from_slice(&body)
        .map_err(|_| ApiError::invalid(r#"Send {"tables": ["sessions"]}."#, Some("tables")))?;
    if tables.is_empty()
        || tables.len() > MAX_CHANGED_SETTINGS
        || !tables.iter().all(|table| setting_key(table))
    {
        return Err(ApiError::invalid(
            format!("Name 1 to {MAX_CHANGED_SETTINGS} tables."),
            Some("tables"),
        ));
    }
    state.backend.data_changed(tables.clone());
    Ok(Json(json!({ "tables": tables })))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationRequestBody {
    message: String,
    #[serde(default)]
    from: Option<String>,
}

/// One line of plain text, however the agent wrote it.
fn plain(text: &str, max: usize) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Asks the person to record an annotation; they start it, or not.
async fn request_annotation(
    State(state): State<ApiState>,
    body: Bytes,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let body: AnnotationRequestBody = serde_json::from_slice(&body).map_err(|_| {
        ApiError::invalid(
            r#"Send {"message": "What to show", "from": "Your name"}."#,
            Some("message"),
        )
    })?;
    let message = plain(&body.message, MAX_REQUEST_CHARS);
    if message.is_empty() {
        return Err(ApiError::invalid(
            "Say what the person should show.",
            Some("message"),
        ));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let asked = state.backend.request_annotation(AnnotationRequest {
        id: id.clone(),
        message,
        from: body
            .from
            .map(|from| plain(&from, MAX_FROM_CHARS))
            .filter(|from| !from.is_empty()),
    });
    if !asked {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "busy",
            "The person is already recording an annotation another request asked for.",
        ));
    }
    Ok((
        StatusCode::CREATED,
        Json(request_json(&id, &AnnotationRequestState::Asked)),
    ))
}

fn request_json(id: &str, state: &AnnotationRequestState) -> serde_json::Value {
    let mut request = json!(state);
    request["id"] = json!(id);
    json!({ "request": request })
}

#[derive(serde::Deserialize)]
struct RequestWait {
    /// Seconds to wait for the request to be over.
    #[serde(default)]
    wait: u64,
}

async fn annotation_request(
    State(state): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(RequestWait { wait }): Query<RequestWait>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let mut request = state.backend.annotation_request();
    let mut stopping = state.stopping.clone();
    let known = request.borrow().is_some();
    if !known {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "There is no such annotation request.",
        ));
    }
    let waited = async {
        tokio::select! {
            _ = request.wait_for(|request| {
                request.as_ref().is_none_or(|(asked, state)| *asked != id || state.over())
            }) => {}
            _ = stopping.changed() => {}
        }
    };
    let _ =
        tokio::time::timeout(Duration::from_secs(wait.min(MAX_REQUEST_WAIT_SECS)), waited).await;
    let current = state.backend.annotation_request().borrow().clone();
    Ok(Json(match current {
        Some((asked, state)) if asked == id => request_json(&id, &state),
        _ => request_json(&id, &AnnotationRequestState::Replaced),
    }))
}

/// The audio's length, checking on the way that it can be decoded at all;
/// `None` when the container doesn't say.
async fn audio_duration_ms(path: PathBuf) -> Result<Option<f64>, ApiError> {
    tokio::task::spawn_blocking(move || {
        use rodio::Source;
        let source = anlg_audio_utils::source_from_path(&path).map_err(|_| {
            ApiError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_audio",
                "The file is not audio Librelog can read. Send WAV, MP3, M4A, FLAC, OGG or WebM.",
            )
        })?;
        Ok(source
            .total_duration()
            .map(|duration| duration.as_secs_f64() * 1_000.0))
    })
    .await
    .map_err(|_| ApiError::internal("could not read the audio"))?
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::super::bridge::BoxFuture;
    use super::super::{
        DictationControlState, TranscriptionApiModel, TranscriptionApiProcessing,
        TranscriptionApiWord,
    };
    use super::*;

    const TOKEN: &str = "llt_test-token";
    const BOUNDARY: &str = "librelog-test-boundary";

    /// Answers every job with two timed words, after `delay`, and records the
    /// jobs it was given.
    struct FakeBackend {
        jobs: Mutex<Vec<TranscriptionApiJob>>,
        delay: Duration,
        model: Option<TranscriptionApiModel>,
        settings: Mutex<Vec<Vec<String>>>,
        /// Follows annotation requests, as in the app.
        bridge: super::super::bridge::Bridge,
    }

    fn idle() -> DictationControlState {
        DictationControlState {
            enabled: true,
            ready: true,
            phase: "idle".into(),
            capturing: false,
            pending: 0,
            error: None,
        }
    }

    impl Backend for Arc<FakeBackend> {
        fn transcribe(
            &self,
            job: TranscriptionApiJob,
            hold: Hold,
        ) -> BoxFuture<TranscriptionApiJobOutcome> {
            let fake = Arc::clone(self);
            Box::pin(async move {
                let _hold = hold;
                assert!(job.text.is_some() || std::path::Path::new(&job.file_path).exists());
                let processing = job.processing;
                fake.jobs.lock().unwrap().push(job);
                tokio::time::sleep(fake.delay).await;
                TranscriptionApiJobOutcome::Done {
                    text: match processing {
                        TranscriptionApiProcessing::None => "hello world.".into(),
                        _ => "Hello, world.".into(),
                    },
                    raw_text: "hello world.".into(),
                    words: vec![
                        TranscriptionApiWord {
                            text: " hello".into(),
                            start_ms: 100.0,
                            end_ms: 450.0,
                        },
                        TranscriptionApiWord {
                            text: " world.".into(),
                            start_ms: 500.0,
                            end_ms: 900.0,
                        },
                    ],
                    language: Some("en".into()),
                    model: "fake-model".into(),
                    processing_outcome: (processing != TranscriptionApiProcessing::None)
                        .then(|| "cleaned".into()),
                    processing_reason: None,
                }
            })
        }

        fn model(&self) -> Option<TranscriptionApiModel> {
            self.model.clone()
        }

        fn app_control(&self, request: AppControlRequest) -> BoxFuture<AppControlOutcome> {
            Box::pin(async move {
                match request.action {
                    AppControlAction::MeetingStart => AppControlOutcome::Done {
                        changed: true,
                        session_id: request.session_id,
                    },
                    _ => AppControlOutcome::Failed {
                        code: "turned_off".into(),
                        message: "Off.".into(),
                    },
                }
            })
        }

        /// Prints "Hello, world." for a printing start, finds nothing to
        /// stop, and is always idle.
        fn control(&self, request: DictationControlRequest) -> BoxFuture<DictationControlOutcome> {
            Box::pin(async move {
                match (request.action, request.print) {
                    (DictationControlAction::Start, true) => DictationControlOutcome::Printed {
                        state: idle(),
                        text: "Hello, world.".into(),
                        raw_text: "hello world".into(),
                    },
                    (DictationControlAction::Cancel, _) => DictationControlOutcome::Failed {
                        code: "busy".into(),
                        message: "Busy.".into(),
                    },
                    (action, _) => DictationControlOutcome::Done {
                        state: idle(),
                        changed: action == DictationControlAction::Start,
                    },
                }
            })
        }

        fn meeting_clips(
            &self,
            meeting_id: String,
            ranges: Vec<clips::ClipRange>,
        ) -> BoxFuture<Result<Vec<Vec<u8>>, ClipError>> {
            Box::pin(async move {
                match meeting_id.as_str() {
                    "a b" => Ok((0..ranges.len())
                        .map(|i| if i == 0 { b"mp3".to_vec() } else { Vec::new() })
                        .collect()),
                    "silent" => Err(ClipError::NoRecording),
                    _ => Err(ClipError::NoMeeting),
                }
            })
        }

        fn settings_changed(&self, keys: Vec<String>) {
            self.settings.lock().unwrap().push(keys);
        }

        fn data_changed(&self, tables: Vec<String>) {
            self.settings.lock().unwrap().push(tables);
        }

        fn request_annotation(&self, request: AnnotationRequest) -> bool {
            self.settings
                .lock()
                .unwrap()
                .push(vec![request.message.clone()]);
            self.bridge.request_annotation(request)
        }

        fn annotation_request(
            &self,
        ) -> tokio::sync::watch::Receiver<Option<super::super::bridge::RequestStatus>> {
            self.bridge.annotation_request()
        }
    }

    struct Server {
        url: String,
        fake: Arc<FakeBackend>,
        meeting: tokio::sync::watch::Sender<MeetingStatus>,
        stopping: tokio::sync::watch::Sender<()>,
    }

    async fn serve(delay: Duration, max_upload_bytes: usize) -> Server {
        let fake = Arc::new(FakeBackend {
            jobs: Mutex::default(),
            settings: Mutex::default(),
            bridge: super::super::bridge::Bridge::new(|_| {}),
            delay,
            model: Some(TranscriptionApiModel {
                id: "fake-model".into(),
                provider: "gguf".into(),
                ready: true,
            }),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let meeting = tokio::sync::watch::Sender::default();
        let (stopping, _) = tokio::sync::watch::channel(());
        let app = router(ApiState {
            backend: Arc::new(Arc::clone(&fake)),
            token: Arc::new(RwLock::new(TOKEN.into())),
            port,
            policy: Arc::new(RwLock::new(Policy {
                max_upload_bytes,
                allowed_origins: vec!["https://allowed.example".into()],
            })),
            queue: Queue::new(),
            uploads: Arc::new(tempfile::tempdir().unwrap()),
            meeting: meeting.subscribe(),
            stopping: stopping.subscribe(),
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Server {
            url: format!("http://127.0.0.1:{port}"),
            fake,
            meeting,
            stopping,
        }
    }

    /// One second of 16 kHz mono silence.
    fn wav() -> Vec<u8> {
        let samples = 16_000u32;
        let data_len = samples * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&32_000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.resize(bytes.len() + data_len as usize, 0);
        bytes
    }

    fn form(file: &[u8], fields: &[(&str, &str)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend_from_slice(
                format!(
                    "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"clip.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(file);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        body
    }

    fn post(server: &Server, body: Vec<u8>) -> reqwest::RequestBuilder {
        reqwest::Client::new()
            .post(format!("{}{TRANSCRIPTIONS_PATH}", server.url))
            .bearer_auth(TOKEN)
            .header(
                "content-type",
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(body)
    }

    async fn error_code(response: reqwest::Response) -> (u16, String) {
        let status = response.status().as_u16();
        let body: serde_json::Value = response.json().await.unwrap();
        (status, body["error"]["code"].as_str().unwrap().to_string())
    }

    #[tokio::test]
    async fn meeting_clips_answer_in_order_and_say_why_there_are_none() {
        let server = serve(Duration::ZERO, 1024).await;
        let ask = async |id: &str, token: &str| {
            let response = reqwest::Client::new()
                .post(format!("{}/v1/meetings/{id}/clips", server.url))
                .bearer_auth(token)
                .body(r#"{"clips":[{"start_ms":0,"end_ms":900},{"start_ms":5,"end_ms":6}]}"#)
                .send()
                .await
                .unwrap();
            let status = response.status().as_u16();
            (status, response.json::<serde_json::Value>().await.unwrap())
        };
        let (status, body) = ask("a%20b", TOKEN).await;
        assert_eq!(status, 200);
        assert_eq!(body["clips"][0]["data"], "bXAz");
        assert_eq!(body["clips"][0]["mime_type"], "audio/mpeg");
        assert!(body["clips"][1]["data"].is_null());
        let (status, body) = ask("silent", TOKEN).await;
        assert_eq!(
            (status, &body["error"]["code"]),
            (404, &json!("no_recording"))
        );
        assert_eq!(ask("other", TOKEN).await.0, 404);
        assert_eq!(ask("a%20b", "wrong").await.0, 401);
    }

    #[tokio::test]
    async fn only_the_token_holder_on_this_host_and_an_allowed_origin_get_through() {
        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let client = reqwest::Client::new();
        let health = format!("{}{HEALTH_PATH}", server.url);

        let missing = client.get(&health).send().await.unwrap();
        assert_eq!(missing.headers()["www-authenticate"], "Bearer");
        assert_eq!(error_code(missing).await, (401, "invalid_api_key".into()));
        let wrong = client
            .get(&health)
            .bearer_auth("llt_wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), 401);

        let rebound = client
            .get(&health)
            .bearer_auth(TOKEN)
            .header("host", "attacker.example")
            .send()
            .await
            .unwrap();
        assert_eq!(error_code(rebound).await, (403, "invalid_host".into()));

        let page = client
            .get(&health)
            .bearer_auth(TOKEN)
            .header("origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(error_code(page).await, (403, "origin_not_allowed".into()));

        let allowed = client
            .get(&health)
            .bearer_auth(TOKEN)
            .header("origin", "https://allowed.example")
            .send()
            .await
            .unwrap();
        assert_eq!(
            allowed.headers()["access-control-allow-origin"],
            "https://allowed.example"
        );
        assert_eq!(allowed.headers()["cache-control"], "no-store");
        let body: serde_json::Value = allowed.json().await.unwrap();
        assert_eq!(body["api_version"], API_VERSION);
        assert_eq!(body["model"]["id"], "fake-model");

        let models: serde_json::Value = client
            .get(format!("{}{MODELS_PATH}", server.url))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(models["data"][0]["id"], "fake-model");
    }

    #[tokio::test]
    async fn transcriptions_answer_in_every_openai_format_with_word_times_and_processing() {
        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let send =
            |fields: Vec<(&'static str, &'static str)>| post(&server, form(&wav(), &fields)).send();

        let json: serde_json::Value = send(vec![("model", "whisper-1")])
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(json, json!({ "text": "hello world." }));

        let text = send(vec![("response_format", "text")]).await.unwrap();
        assert!(
            text.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/plain")
        );
        assert_eq!(text.text().await.unwrap(), "hello world.");

        let srt = send(vec![("response_format", "srt")])
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(srt, "1\n00:00:00,100 --> 00:00:00,900\nhello world.\n\n");
        let vtt = send(vec![("response_format", "vtt")])
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:00.100 --> 00:00:00.900\nhello world.\n\n"
        );

        let verbose: serde_json::Value = send(vec![
            ("response_format", "verbose_json"),
            ("timestamp_granularities[]", "word"),
            ("timestamp_granularities[]", "segment"),
            ("language", "en"),
            ("librelog_processing", "rules"),
        ])
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(verbose["duration"], 1.0);
        assert_eq!(verbose["language"], "en");
        assert_eq!(verbose["text"], "Hello, world.");
        assert_eq!(
            verbose["words"],
            json!([
                { "word": "hello", "start": 0.1, "end": 0.45 },
                { "word": "world.", "start": 0.5, "end": 0.9 },
            ])
        );
        assert_eq!(verbose["segments"][0]["text"], "hello world.");
        assert_eq!(verbose["librelog"]["raw_text"], "hello world.");
        assert_eq!(verbose["librelog"]["processing"], "rules");

        let segments_only: serde_json::Value = send(vec![("response_format", "verbose_json")])
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(segments_only.get("words").is_none());
        assert!(segments_only.get("librelog").is_none());

        let jobs = server.fake.jobs.lock().unwrap();
        assert_eq!(jobs[4].language.as_deref(), Some("en"));
        assert_eq!(jobs[4].processing, TranscriptionApiProcessing::Rules);
    }

    #[tokio::test]
    async fn oversized_unreadable_and_queued_past_the_bound_uploads_are_refused() {
        let server = serve(Duration::from_millis(400), 64 * 1024).await;

        let large = post(&server, form(&vec![0; 100 * 1024], &[]))
            .send()
            .await
            .unwrap();
        assert_eq!(error_code(large).await, (413, "file_too_large".into()));
        let not_audio = post(&server, form(b"not audio at all", &[]))
            .send()
            .await
            .unwrap();
        assert_eq!(
            error_code(not_audio).await,
            (415, "unsupported_audio".into())
        );
        let no_file = reqwest::Client::new()
            .post(format!("{}{TRANSCRIPTIONS_PATH}", server.url))
            .bearer_auth(TOKEN)
            .header("content-type", format!("multipart/form-data; boundary={BOUNDARY}"))
            .body(format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nx\r\n--{BOUNDARY}--\r\n"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(error_code(no_file).await, (400, "invalid_request".into()));

        let requests = (0..1 + MAX_WAITING + 1)
            .map(|_| tokio::spawn(post(&server, form(&wav(), &[])).send()))
            .collect::<Vec<_>>();
        let mut statuses = Vec::new();
        for request in requests {
            statuses.push(request.await.unwrap().unwrap().status().as_u16());
        }
        statuses.sort();
        assert_eq!(statuses, [200, 200, 200, 200, 200, 429]);
    }

    #[tokio::test]
    async fn a_stalled_upload_times_out_and_other_endpoints_refuse_large_bodies() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let address = server.url.trim_start_matches("http://");
        let mut stalled = tokio::net::TcpStream::connect(address).await.unwrap();
        let head = form(&wav(), &[]);
        stalled
            .write_all(
                format!(
                    "POST {TRANSCRIPTIONS_PATH} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: multipart/form-data; boundary={BOUNDARY}\r\nContent-Length: {}\r\n\r\n",
                    head.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        stalled.write_all(&head[..head.len() / 2]).await.unwrap();
        let mut response = vec![0; 64];
        let read = tokio::time::timeout(UPLOAD_TIMEOUT * 4, stalled.read(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(
            response[..read].starts_with(b"HTTP/1.1 408"),
            "{}",
            String::from_utf8_lossy(&response[..read])
        );

        let large = reqwest::Client::new()
            .post(format!("{}/v1/dictation/start", server.url))
            .bearer_auth(TOKEN)
            .body(vec![b' '; MAX_BODY_BYTES + 1])
            .send()
            .await
            .unwrap();
        assert_eq!(large.status(), 413);
    }

    #[tokio::test]
    async fn text_is_processed_without_an_upload() {
        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let client = reqwest::Client::new();
        let url = format!("{}{TEXT_PROCESS_PATH}", server.url);

        let processed: serde_json::Value = client
            .post(&url)
            .bearer_auth(TOKEN)
            .body(r#"{"text": "hello world", "processing": "cleanup"}"#)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(processed["text"], "Hello, world.");
        assert_eq!(processed["processing"], "cleanup");

        for body in [
            r#"{"text": "  "}"#,
            r#"{"text": "a", "processing": "none"}"#,
            "nope",
        ] {
            let refused = client
                .post(&url)
                .bearer_auth(TOKEN)
                .body(body)
                .send()
                .await
                .unwrap();
            assert_eq!(error_code(refused).await, (400, "invalid_request".into()));
        }
    }

    #[tokio::test]
    async fn dictation_commands_reach_the_app_and_settings_changes_are_announced() {
        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let client = reqwest::Client::new();
        let url = |path: &str| format!("{}{path}", server.url);

        let status: serde_json::Value = client
            .get(url(DICTATION_STATUS_PATH))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status["dictation"]["phase"], "idle");
        assert_eq!(status["changed"], false);

        let started: serde_json::Value = client
            .post(url("/v1/dictation/start"))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(started["changed"], true);
        let printed: serde_json::Value = client
            .post(url("/v1/dictation/start"))
            .bearer_auth(TOKEN)
            .body(r#"{"print": true}"#)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(printed["text"], "Hello, world.");
        assert_eq!(printed["raw_text"], "hello world");

        let stop_printing = client
            .post(url("/v1/dictation/stop"))
            .bearer_auth(TOKEN)
            .body(r#"{"print": true}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(
            error_code(stop_printing).await,
            (400, "invalid_request".into())
        );
        let busy = client
            .post(url("/v1/dictation/cancel"))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(error_code(busy).await, (409, "busy".into()));
        let unauthorized = client
            .post(url("/v1/dictation/toggle"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), 401);

        let changed = client
            .post(url(SETTINGS_CHANGED_PATH))
            .bearer_auth(TOKEN)
            .body(r#"{"keys": ["personalization_dictionary_terms"]}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(changed.status(), 200);
        let refused = client
            .post(url(SETTINGS_CHANGED_PATH))
            .bearer_auth(TOKEN)
            .body(r#"{"keys": ["DROP TABLE"]}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(error_code(refused).await, (400, "invalid_request".into()));
        assert_eq!(
            *server.fake.settings.lock().unwrap(),
            [vec!["personalization_dictionary_terms".to_string()]]
        );

        let data = client
            .post(url(DATA_CHANGED_PATH))
            .bearer_auth(TOKEN)
            .body(r#"{"tables": ["sessions", "session_documents"]}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(data.status(), 200);
        assert_eq!(
            server.fake.settings.lock().unwrap().last().unwrap(),
            &["sessions".to_string(), "session_documents".to_string()]
        );
    }

    /// Reads the stream until it holds a whole event, and returns its data.
    async fn next_event(response: &mut reqwest::Response, buffer: &mut String) -> Option<String> {
        loop {
            if let Some(end) = buffer.find("\n\n") {
                let event: String = buffer.drain(..end + 2).collect();
                if let Some(data) = event.lines().find_map(|line| line.strip_prefix("data: ")) {
                    return Some(data.to_string());
                }
                continue;
            }
            let chunk = tokio::time::timeout(Duration::from_secs(5), response.chunk())
                .await
                .unwrap()
                .unwrap()?;
            buffer.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }

    #[tokio::test]
    async fn control_commands_reach_the_app_and_only_a_start_names_a_note() {
        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let client = reqwest::Client::new();
        for (path, body, status, field, expected) in [
            (
                "/v1/meeting/start",
                r#"{"session_id":"m-1","from":"Claude"}"#,
                200,
                "/session_id",
                "m-1",
            ),
            (
                "/v1/meeting/stop",
                r#"{"session_id":"m-1"}"#,
                400,
                "/error/param",
                "session_id",
            ),
            (
                "/v1/meeting/mute",
                r#"{"session_id":"m-1"}"#,
                400,
                "/error/param",
                "session_id",
            ),
            ("/v1/app/annotate", "", 409, "/error/code", "turned_off"),
            ("/v1/app/quit", "", 404, "/error/code", "not_found"),
        ] {
            let response = client
                .post(format!("{}{path}", server.url))
                .bearer_auth(TOKEN)
                .body(body)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), status, "{path}");
            let answer: serde_json::Value = response.json().await.unwrap();
            assert_eq!(answer.pointer(field).unwrap(), expected, "{path}");
        }
        let refused = client
            .post(format!("{}/v1/meeting/start", server.url))
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn an_annotation_is_asked_for_and_waited_on() {
        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let client = reqwest::Client::new();
        let url = |path: &str| format!("{}{ANNOTATION_REQUESTS_PATH}{path}", server.url);
        let ask = |body: &'static str| client.post(url("")).bearer_auth(TOKEN).body(body).send();
        for bad in [r#"{"message": " \n"}"#, "{}"] {
            assert_eq!(ask(bad).await.unwrap().status(), StatusCode::BAD_REQUEST);
        }
        let asked = ask(r#"{"message": "Show me\nthe bug", "from": "Claude Code"}"#)
            .await
            .unwrap();
        assert_eq!(asked.status(), StatusCode::CREATED);
        let asked: serde_json::Value = asked.json().await.unwrap();
        assert_eq!(asked["request"]["state"], "asked");
        assert_eq!(
            server.fake.settings.lock().unwrap().last().unwrap(),
            &["Show me the bug"]
        );
        let id = asked["request"]["id"].as_str().unwrap().to_string();
        let look = |id: &str, wait: u32| {
            let request = client
                .get(url(&format!("/{id}?wait={wait}")))
                .bearer_auth(TOKEN);
            async move {
                let reply: serde_json::Value = request.send().await.unwrap().json().await.unwrap();
                reply["request"].clone()
            }
        };
        assert_eq!(look(&id, 0).await["state"], "asked");
        assert_eq!(look("other", 0).await["state"], "replaced");

        let bridge = &server.fake.bridge;
        bridge.set_annotation_request(&id, AnnotationRequestState::Recording);
        assert_eq!(
            ask(r#"{"message": "Another"}"#).await.unwrap().status(),
            StatusCode::CONFLICT
        );
        let (done, ()) = tokio::join!(look(&id, 20), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            bridge.set_annotation_request(
                &id,
                AnnotationRequestState::Done {
                    annotation_id: "annotation-1".into(),
                },
            );
        });
        assert_eq!(
            done,
            json!({ "id": id, "state": "done", "annotation_id": "annotation-1" })
        );
    }

    #[tokio::test]
    async fn the_meeting_status_is_read_and_followed_until_the_server_stops() {
        let server = serve(Duration::ZERO, 1024 * 1024).await;
        let client = reqwest::Client::new();
        let url = |path: &str| format!("{}{path}", server.url);

        let status: serde_json::Value = client
            .get(url(MEETING_STATUS_PATH))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status["meeting"]["phase"], "inactive");
        assert_eq!(status["meeting"]["sessionId"], serde_json::Value::Null);

        let refused = client.get(url(MEETING_EVENTS_PATH)).send().await.unwrap();
        assert_eq!(refused.status(), 401);

        let mut events = client
            .get(url(MEETING_EVENTS_PATH))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(events.headers()[header::CONTENT_TYPE], "text/event-stream");
        let mut buffer = String::new();
        let first: serde_json::Value =
            serde_json::from_str(&next_event(&mut events, &mut buffer).await.unwrap()).unwrap();
        assert_eq!(first["meeting"]["phase"], "inactive");

        server.meeting.send_replace(MeetingStatus {
            phase: super::super::MeetingPhase::Recording,
            session_id: Some("session-1".into()),
            started_at: Some("2026-12-21T10:00:00Z".into()),
            seconds: 3,
            levels: super::super::MeetingLevels {
                mic: 0.5,
                speaker: 0.25,
            },
            ..MeetingStatus::default()
        });
        let recording: serde_json::Value =
            serde_json::from_str(&next_event(&mut events, &mut buffer).await.unwrap()).unwrap();
        assert_eq!(recording["meeting"]["phase"], "recording");
        assert_eq!(recording["meeting"]["sessionId"], "session-1");
        assert_eq!(recording["meeting"]["levels"]["mic"], 0.5);

        let polled: serde_json::Value = client
            .get(url(MEETING_STATUS_PATH))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(polled["meeting"]["startedAt"], "2026-12-21T10:00:00Z");

        server.stopping.send_replace(());
        assert_eq!(next_event(&mut events, &mut buffer).await, None);
    }
}
