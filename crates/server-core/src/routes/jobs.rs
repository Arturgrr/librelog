//! Jobs, models and search, as the app asks for them.

use std::time::Duration;

use anlg_agent_access as access;
use anlg_server_protocol::{
    CreateJob, Event, Job, JobStatus, Model, ModelKind, ModelState, SearchRequest, TokenScope,
    parse_enum,
};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::get, routing::post};
use serde::Deserialize;

use crate::auth::{Caller, space_role};
use crate::engine::EmbedPurpose;
use crate::events::Audience;
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/jobs", post(create).get(list))
        .route("/v1/jobs/{id}", get(one).delete(cancel))
        .route("/v1/models", get(models))
        .route(
            "/v1/models/{kind}/{*id}",
            post(pull_model).delete(delete_model),
        )
        .route("/v1/search", post(search_meaning))
        .route("/v1/search/words", post(search_words))
        .route("/v1/spaces/{space_id}/notes/{note_id}", get(note))
        .route(
            "/v1/spaces/{space_id}/notes/{note_id}/transcript",
            get(note_transcript),
        )
}

async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreateJob>,
) -> Result<Json<Job>> {
    caller.require(TokenScope::Write)?;
    if body.kind == anlg_server_protocol::JobKind::Video {
        return Err(Error::bad_request("Video jobs start from a publication."));
    }
    Ok(Json(
        crate::jobs::enqueue(&state, &caller.user_id, body, None).await?,
    ))
}

#[derive(Deserialize)]
struct ListQuery {
    status: Option<String>,
    limit: Option<i64>,
}

async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Job>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        "SELECT * FROM jobs WHERE user_id = $1 AND ($2 IS NULL OR status = $2)
         ORDER BY created_at DESC LIMIT $3",
    )
    .bind(&caller.user_id)
    .bind(&query.status)
    .bind(query.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(crate::jobs::job_from_row).collect()))
}

#[derive(Deserialize)]
struct OneQuery {
    /// Wait up to this many seconds for the job to end.
    wait: Option<u64>,
    /// Delete an ephemeral job's result once read.
    #[serde(default)]
    consume: bool,
}

async fn one(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Query(query): Query<OneQuery>,
) -> Result<Json<Job>> {
    caller.require(TokenScope::Read)?;
    let (_, owner) = crate::jobs::load(&state, &id).await?;
    if owner != caller.user_id {
        return Err(Error::not_found("job"));
    }
    let job = match query.wait {
        Some(seconds) => {
            crate::jobs::wait(&state, &id, Duration::from_secs(seconds.min(120))).await?
        }
        None => crate::jobs::load(&state, &id).await?.0,
    };
    if query.consume && job.status == JobStatus::Done {
        sqlx::query("UPDATE jobs SET result = NULL, input = '{}' WHERE id = $1 AND ephemeral = 1")
            .bind(&id)
            .execute(state.db.pool())
            .await?;
    }
    Ok(Json(job))
}

async fn cancel(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let (_, owner) = crate::jobs::load(&state, &id).await?;
    if owner != caller.user_id {
        return Err(Error::not_found("job"));
    }
    crate::jobs::cancel(&state, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_models(state: &AppState) -> Result<Vec<Model>> {
    let settings = state.settings().await?;
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let mut models = engine
        .models()
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    for model in &mut models {
        let selected = match model.kind {
            ModelKind::Transcription => &settings.stt_model,
            ModelKind::Llm => &settings.llm_model,
            ModelKind::Embedding => &settings.embedding_model,
        };
        model.in_use = selected.as_deref() == Some(model.id.as_str())
            || (selected.is_none()
                && model.state == ModelState::Installed
                && model.kind == ModelKind::Embedding);
    }
    Ok(models)
}

async fn models(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<Model>>> {
    caller.require(TokenScope::Read)?;
    Ok(Json(list_models(&state).await?))
}

async fn pull_model(
    State(state): State<AppState>,
    caller: Caller,
    Path((kind, id)): Path<(String, String)>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    let kind: ModelKind = parse_enum(&kind).ok_or_else(|| Error::bad_request("unknown kind"))?;
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let state2 = state.clone();
    tokio::spawn(async move {
        state2.events.send(Audience::Admins, Event::Models);
        if let Err(error) = engine.pull(kind, &id).await {
            state2
                .db
                .record_error("model download", &error.to_string())
                .await;
        }
        state2.events.send(Audience::Admins, Event::Models);
    });
    Ok(StatusCode::ACCEPTED)
}

async fn delete_model(
    State(state): State<AppState>,
    caller: Caller,
    Path((kind, id)): Path<(String, String)>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    let kind: ModelKind = parse_enum(&kind).ok_or_else(|| Error::bad_request("unknown kind"))?;
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    engine
        .delete(kind, &id)
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    state.events.send(Audience::Admins, Event::Models);
    Ok(StatusCode::NO_CONTENT)
}

/// Search by meaning in one plain space, with the vectors the server made.
pub async fn semantic(
    state: &AppState,
    space_id: &str,
    input: access::SemanticSearchInput,
) -> Result<access::SemanticSearchPage> {
    let replica = state.replicas.get(space_id).await?;
    let settings = state.settings().await?;
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let embeddings = engine
        .embed(
            std::slice::from_ref(&input.query),
            EmbedPurpose::Query,
            settings.embedding_model.as_deref(),
        )
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let vector = embeddings
        .vectors
        .into_iter()
        .next()
        .ok_or_else(|| Error::unavailable("no vector"))?;
    let index = access::semantic_index_status(replica.pool(), &embeddings.model).await?;
    let meetings =
        access::semantic_search(replica.pool(), &embeddings.model, &vector, &input).await?;
    Ok(access::SemanticSearchPage { meetings, index })
}

async fn readable_plain_space(state: &AppState, caller: &Caller, space_id: &str) -> Result<()> {
    caller.require(TokenScope::Read)?;
    space_role(state, caller, space_id).await?;
    let encrypted: i64 = sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1")
        .bind(space_id)
        .fetch_one(state.db.pool())
        .await?;
    if encrypted == 1 {
        return Err(Error::bad_request(
            "The server cannot read an encrypted space; search it in the app.",
        ));
    }
    Ok(())
}

async fn search_meaning(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<SearchRequest>,
) -> Result<Json<access::SemanticSearchPage>> {
    readable_plain_space(&state, &caller, &body.space_id).await?;
    let input = access::SemanticSearchInput {
        query: body.query,
        from: body.from,
        to: body.to,
        folder_path: body.folder_path,
        limit: body.limit.map(|l| l.clamp(1, 50) as u32),
    };
    Ok(Json(semantic(&state, &body.space_id, input).await?))
}

async fn search_words(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<SearchRequest>,
) -> Result<Json<access::MeetingSearchPage>> {
    readable_plain_space(&state, &caller, &body.space_id).await?;
    let replica = state.replicas.get(&body.space_id).await?;
    let input: access::SearchMeetingsInput = serde_json::from_value(serde_json::json!({
        "query": body.query,
        "from": body.from,
        "to": body.to,
        "folder_path": body.folder_path,
        "limit": body.limit,
    }))?;
    Ok(Json(access::search_meetings(replica.pool(), input).await?))
}

/// One note of a plain space, for its members and for people it is shared with.
async fn note(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, note_id)): Path<(String, String)>,
) -> Result<Json<access::LocalMeeting>> {
    caller.require(TokenScope::Read)?;
    super::spaces::note_permission(&state, &caller, &space_id, &note_id).await?;
    let replica = state.replicas.get(&space_id).await?;
    let input: access::GetMeetingInput =
        serde_json::from_value(serde_json::json!({ "meeting_id": note_id }))?;
    let meeting = access::get_meeting(replica.pool(), input).await?;
    Ok(Json(access::local_meeting(replica.pool(), meeting).await?))
}

#[derive(Deserialize)]
struct TranscriptQuery {
    offset: Option<u32>,
    limit: Option<u32>,
}

async fn note_transcript(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, note_id)): Path<(String, String)>,
    Query(query): Query<TranscriptQuery>,
) -> Result<Json<access::TranscriptPage>> {
    caller.require(TokenScope::Read)?;
    super::spaces::note_permission(&state, &caller, &space_id, &note_id).await?;
    let replica = state.replicas.get(&space_id).await?;
    let input: access::GetMeetingTranscriptInput = serde_json::from_value(serde_json::json!({
        "meeting_id": note_id,
        "offset": query.offset,
        "limit": query.limit,
    }))?;
    Ok(Json(
        access::get_meeting_transcript(replica.pool(), input).await?,
    ))
}

/// Rows of the plain spaces' copies that the server indexes in the background.
pub async fn index_space(state: &AppState, space_id: &str) -> Result<usize> {
    let replica = state.replicas.get(space_id).await?;
    let settings = state.settings().await?;
    let Ok(engine) = state.engine.current() else {
        return Ok(0);
    };
    // Learn the model id from a probe so vectors of two models never mix.
    let probe = match engine
        .embed(
            &["probe".into()],
            EmbedPurpose::Query,
            settings.embedding_model.as_deref(),
        )
        .await
    {
        Ok(probe) => probe,
        Err(crate::engine::EngineError::NotConfigured(_)) => return Ok(0),
        Err(error) => return Err(Error::unavailable(error.to_string())),
    };
    let model = probe.model;
    let backlog = access::semantic_index_backlog(replica.pool(), &model).await?;
    let mut indexed = 0;
    for session_id in backlog {
        let Some(mut job) =
            access::prepare_semantic_index(replica.pool(), &model, &session_id).await?
        else {
            continue;
        };
        let passages = job.pending_passages();
        if !passages.is_empty() {
            let vectors = engine
                .embed(
                    &passages,
                    EmbedPurpose::Passage,
                    settings.embedding_model.as_deref(),
                )
                .await
                .map_err(|e| Error::unavailable(e.to_string()))?;
            job.fill(vectors.vectors)?;
        }
        if access::commit_semantic_index(replica.pool(), &model, job).await? {
            indexed += 1;
        }
    }
    Ok(indexed)
}
