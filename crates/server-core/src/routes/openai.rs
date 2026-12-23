//! The OpenAI API, so the app's existing "OpenAI-compatible" transcription
//! and language model providers can point at a Librelog server as is.
//! Transcriptions go through the job queue like any other job.

use std::time::Duration;

use anlg_server_protocol::{CreateJob, FileKind, JobKind, JobStatus, TokenScope, Transcript};
use axum::body::Body;
use axum::extract::{Multipart, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use serde_json::{Value, json};

use crate::auth::Caller;
use crate::engine::EmbedPurpose;
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/openai/v1/models", get(models))
        .route("/openai/v1/audio/transcriptions", post(transcriptions))
        .route("/openai/v1/chat/completions", post(chat))
        .route("/openai/v1/embeddings", post(embeddings))
}

async fn models(State(state): State<AppState>, caller: Caller) -> Result<Json<Value>> {
    caller.require(TokenScope::Read)?;
    let models = super::jobs::list_models(&state).await?;
    Ok(Json(json!({
        "object": "list",
        "data": models
            .iter()
            .filter(|m| m.state == anlg_server_protocol::ModelState::Installed)
            .map(|m| json!({ "id": m.id, "object": "model", "owned_by": "librelog" }))
            .collect::<Vec<_>>(),
    })))
}

async fn transcriptions(
    State(state): State<AppState>,
    caller: Caller,
    mut form: Multipart,
) -> Result<Response> {
    caller.require(TokenScope::Write)?;
    let mut audio: Option<(String, String, bytes::Bytes)> = None;
    let mut fields = serde_json::Map::new();
    let mut response_format = "json".to_string();
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|e| Error::bad_request(e.to_string()))?
    {
        let name = field.name().unwrap_or_default().to_string();
        if name == "file" {
            let file_name = field.file_name().unwrap_or("audio").to_string();
            let mime = field
                .content_type()
                .unwrap_or("application/octet-stream")
                .to_string();
            let bytes = field
                .bytes()
                .await
                .map_err(|e| Error::bad_request(e.to_string()))?;
            audio = Some((file_name, mime, bytes));
        } else {
            let value = field
                .text()
                .await
                .map_err(|e| Error::bad_request(e.to_string()))?;
            match name.as_str() {
                "response_format" => response_format = value,
                "language" | "prompt" => {
                    fields.insert(name, Value::String(value));
                }
                // The app's provider names a model the server may not have;
                // the owner's choice in Settings wins unless it is installed.
                "model" if !value.is_empty() && value != "default" => {
                    fields.insert("requestedModel".into(), Value::String(value));
                }
                _ => {}
            }
        }
    }
    let (name, mime, bytes) =
        audio.ok_or_else(|| Error::bad_request("Send the audio as `file`."))?;
    let mime = if mime == "application/octet-stream" {
        guess_mime(&name).to_string()
    } else {
        mime
    };
    if let Some(requested) = fields.remove("requestedModel")
        && let Ok(models) = super::jobs::list_models(&state).await
        && models.iter().any(|m| {
            m.kind == anlg_server_protocol::ModelKind::Transcription
                && m.state == anlg_server_protocol::ModelState::Installed
                && Some(m.id.as_str()) == requested.as_str()
        })
    {
        fields.insert("model".into(), requested);
    }

    let file = super::files::create_file(
        &state,
        &caller,
        &anlg_server_protocol::CreateFile {
            space_id: None,
            kind: FileKind::JobInput,
            name,
            mime,
            size_bytes: bytes.len() as i64,
            sha256: None,
            encrypted: false,
            parent_id: None,
        },
    )
    .await?;
    let part_size = file.part_size as usize;
    for (index, chunk) in bytes.chunks(part_size).enumerate() {
        state
            .blobs
            .put(
                &super::files::part_key(&file.id, index as i64),
                bytes::Bytes::copy_from_slice(chunk),
            )
            .await?;
        sqlx::query("INSERT INTO file_parts (file_id, part, size_bytes) VALUES ($1, $2, $3)")
            .bind(&file.id)
            .bind(index as i64)
            .bind(chunk.len() as i64)
            .execute(state.db.pool())
            .await?;
    }
    sqlx::query("UPDATE files SET status = 'ready', size_bytes = $1, completed_at = $2, expires_at = NULL WHERE id = $3")
        .bind(bytes.len() as i64)
        .bind(crate::util::now_ms())
        .bind(&file.id)
        .execute(state.db.pool())
        .await?;

    let job = crate::jobs::enqueue(
        &state,
        &caller.user_id,
        CreateJob {
            kind: JobKind::Transcribe,
            space_id: None,
            file_id: Some(file.id.clone()),
            input: Value::Object(fields),
            priority: Some(crate::jobs::PRIORITY_INTERACTIVE),
            ephemeral: true,
        },
        None,
    )
    .await?;
    let job = crate::jobs::wait(&state, &job.id, Duration::from_secs(3 * 60 * 60)).await?;
    match job.status {
        JobStatus::Done => {}
        JobStatus::Failed | JobStatus::Canceled => {
            return Err(Error::unavailable(
                job.error
                    .unwrap_or_else(|| "The transcription failed.".into()),
            ));
        }
        _ => return Err(Error::unavailable("The transcription is taking too long.")),
    }
    sqlx::query("UPDATE jobs SET result = NULL WHERE id = $1")
        .bind(&job.id)
        .execute(state.db.pool())
        .await?;
    let transcript: Transcript = serde_json::from_value(job.result.unwrap_or_default())?;
    Ok(match response_format.as_str() {
        "text" => transcript.text.into_response(),
        "vtt" => crate::jobs::to_vtt(&transcript).into_response(),
        "verbose_json" => Json(verbose_json(&transcript)).into_response(),
        _ => Json(json!({ "text": transcript.text })).into_response(),
    })
}

fn verbose_json(transcript: &Transcript) -> Value {
    let seconds = |ms: i64| ms as f64 / 1000.0;
    json!({
        "task": "transcribe",
        "language": transcript.language,
        "duration": transcript.duration_ms.map(seconds),
        "text": transcript.text,
        "segments": transcript.segments.iter().enumerate().map(|(i, s)| json!({
            "id": i,
            "start": seconds(s.start_ms),
            "end": seconds(s.end_ms),
            "text": s.text,
            "speaker": s.speaker,
        })).collect::<Vec<_>>(),
        "words": transcript.segments.iter().flat_map(|s| s.words.iter()).map(|w| json!({
            "word": w.text,
            "start": seconds(w.start_ms),
            "end": seconds(w.end_ms),
        })).collect::<Vec<_>>(),
    })
}

fn guess_mime(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "webm" => "audio/webm",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

/// Chat streams straight through: a queue in front of a conversation would
/// only add waiting. The per-person job limit still bounds background work.
async fn chat(
    State(state): State<AppState>,
    caller: Caller,
    Json(mut body): Json<Value>,
) -> Result<Response> {
    caller.require(TokenScope::Write)?;
    state
        .policy
        .check_compute(&state, &caller.user_id, JobKind::Chat)
        .await?;
    let settings = state.settings().await?;
    let requested = body
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let installed = super::jobs::list_models(&state).await.unwrap_or_default();
    let known = installed.iter().any(|m| {
        m.kind == anlg_server_protocol::ModelKind::Llm
            && m.state == anlg_server_protocol::ModelState::Installed
            && m.id == requested
    });
    if !known {
        body["model"] = Value::String(settings.llm_model.clone().unwrap_or_default());
    }
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let upstream = engine
        .chat(body)
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let content_type = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or(HeaderValue::from_static("application/json"));
    let mut response = Body::from_stream(upstream.bytes_stream()).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, content_type);
    Ok(response)
}

async fn embeddings(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<Value>,
) -> Result<Json<Value>> {
    caller.require(TokenScope::Read)?;
    let inputs: Vec<String> = match body.get("input") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => {
            return Err(Error::bad_request(
                "Send `input` as a string or a list of strings.",
            ));
        }
    };
    let settings = state.settings().await?;
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    // e5 models want "query: " or "passage: "; texts that carry one keep it.
    let purpose = if inputs.iter().all(|i| i.starts_with("query: ")) {
        EmbedPurpose::Query
    } else {
        EmbedPurpose::Passage
    };
    let stripped: Vec<String> = inputs
        .iter()
        .map(|i| {
            i.strip_prefix("query: ")
                .or_else(|| i.strip_prefix("passage: "))
                .unwrap_or(i)
                .to_string()
        })
        .collect();
    let embeddings = engine
        .embed(&stripped, purpose, settings.embedding_model.as_deref())
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    Ok(Json(json!({
        "object": "list",
        "model": embeddings.model,
        "data": embeddings.vectors.iter().enumerate().map(|(i, v)| json!({
            "object": "embedding", "index": i, "embedding": v
        })).collect::<Vec<_>>(),
    })))
}
