//! The processing queue: transcription, summaries, chat, embeddings, video
//! and captions, with priorities and a limit of running jobs per person.
//! Workers take jobs from the database, so jobs survive a restart.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anlg_server_protocol::{
    CreateJob, Event, ExecutorKind, Job, JobKind, JobStatus, Transcript, WebhookEvent, enum_str,
    parse_enum,
};
use serde_json::{Value, json};
use sqlx::Row;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::engine::{EmbedPurpose, TranscribeOptions};
use crate::events::Audience;
use crate::util::{new_id, now_ms};
use crate::{AppState, Error, Result};

#[derive(Default)]
pub struct JobSignals {
    wake: Notify,
    finished: Mutex<HashMap<String, Arc<Notify>>>,
    cancels: Mutex<HashMap<String, CancellationToken>>,
}

impl JobSignals {
    fn finished(&self, id: &str) -> Arc<Notify> {
        self.finished
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_default()
            .clone()
    }

    fn notify_finished(&self, id: &str) {
        if let Some(notify) = self.finished.lock().unwrap().remove(id) {
            notify.notify_waiters();
        }
    }
}

pub const PRIORITY_INTERACTIVE: i64 = 100;
pub const PRIORITY_DEFAULT: i64 = 50;
pub const PRIORITY_BACKGROUND: i64 = 10;

pub fn job_from_row(row: &sqlx::any::AnyRow) -> Job {
    let kind: String = row.get("kind");
    let status: String = row.get("status");
    let input: String = row.get("input");
    let result: Option<String> = row.get("result");
    let executor: Option<String> = row.get("executor");
    Job {
        id: row.get("id"),
        kind: parse_enum(&kind).unwrap_or(JobKind::Chat),
        status: parse_enum(&status).unwrap_or(JobStatus::Failed),
        space_id: row.get("space_id"),
        file_id: row.get("file_id"),
        input: serde_json::from_str(&input).unwrap_or_default(),
        result: result.and_then(|r| serde_json::from_str(&r).ok()),
        error: row.get("error"),
        priority: row.get("priority"),
        progress: row.get("progress"),
        executor: executor.and_then(|e| parse_enum(&e)),
        created_at: row.get("created_at"),
        started_at: row.get("started_at"),
        finished_at: row.get("finished_at"),
    }
}

pub async fn load(state: &AppState, id: &str) -> Result<(Job, String)> {
    let row = sqlx::query("SELECT * FROM jobs WHERE id = $1")
        .bind(id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("job"))?;
    Ok((job_from_row(&row), row.get("user_id")))
}

/// Queues a job after checking the file, the space's processing permission
/// and the plan.
pub async fn enqueue(
    state: &AppState,
    user_id: &str,
    request: CreateJob,
    publication_id: Option<&str>,
) -> Result<Job> {
    if let Some(space_id) = &request.space_id {
        let row = sqlx::query(
            "SELECT s.encrypted, s.processing_allowed FROM spaces s JOIN space_members m ON m.space_id = s.id
             WHERE s.id = $1 AND m.user_id = $2 AND s.deleted_at IS NULL",
        )
        .bind(space_id)
        .bind(user_id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("space"))?;
        let encrypted: i64 = row.get("encrypted");
        let allowed: i64 = row.get("processing_allowed");
        if encrypted == 1 && allowed == 0 {
            return Err(Error::forbidden(
                "This space is encrypted and its owner has not let the server process it.",
            ));
        }
    }
    if let Some(file_id) = &request.file_id {
        let status: Option<String> =
            sqlx::query_scalar("SELECT status FROM files WHERE id = $1 AND user_id = $2")
                .bind(file_id)
                .bind(user_id)
                .fetch_optional(state.db.pool())
                .await?;
        match status.as_deref() {
            Some("ready") => {}
            Some(_) => return Err(Error::conflict("The file is still uploading.")),
            None => return Err(Error::not_found("file")),
        }
    } else if matches!(request.kind, JobKind::Transcribe | JobKind::Captions) {
        return Err(Error::bad_request("Transcription needs a fileId."));
    }
    state
        .policy
        .check_compute(state, user_id, request.kind)
        .await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO jobs (id, user_id, space_id, kind, status, priority, file_id, input, ephemeral, publication_id, created_at)
         VALUES ($1, $2, $3, $4, 'queued', $5, $6, $7, $8, $9, $10)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(&request.space_id)
    .bind(enum_str(&request.kind))
    .bind(request.priority.unwrap_or(PRIORITY_DEFAULT).clamp(0, 1000))
    .bind(&request.file_id)
    .bind(request.input.to_string())
    .bind(i64::from(request.ephemeral))
    .bind(publication_id)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    state.jobs.wake.notify_waiters();
    let (job, _) = load(state, &id).await?;
    state.events.send(
        Audience::User(user_id.into()),
        Event::Job { job: job.clone() },
    );
    Ok(job)
}

/// Waits until the job ends or `timeout` passes, then returns it.
pub async fn wait(state: &AppState, id: &str, timeout: Duration) -> Result<Job> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let notify = state.jobs.finished(id);
        let notified = notify.notified();
        let (job, _) = load(state, id).await?;
        if matches!(
            job.status,
            JobStatus::Done | JobStatus::Failed | JobStatus::Canceled
        ) {
            return Ok(job);
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            return load(state, id).await.map(|(job, _)| job);
        }
    }
}

pub async fn cancel(state: &AppState, id: &str) -> Result<()> {
    sqlx::query(
        "UPDATE jobs SET status = 'canceled', finished_at = $1 WHERE id = $2 AND status = 'queued'",
    )
    .bind(now_ms())
    .bind(id)
    .execute(state.db.pool())
    .await?;
    if let Some(token) = state.jobs.cancels.lock().unwrap().get(id) {
        token.cancel();
    }
    state.jobs.notify_finished(id);
    Ok(())
}

/// Jobs left running by a stopped server go back in the queue.
pub async fn requeue_interrupted(state: &AppState) -> Result<u64> {
    let result = sqlx::query(
        "UPDATE jobs SET status = 'queued', started_at = NULL WHERE status = 'running'",
    )
    .execute(state.db.pool())
    .await?;
    Ok(result.rows_affected())
}

pub fn spawn_workers(state: AppState) {
    let workers = state.config.workers.max(1);
    for index in 0..workers {
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                match claim(&state).await {
                    Ok(Some(row)) => run(&state, row).await,
                    Ok(None) => {
                        let _ = tokio::time::timeout(
                            Duration::from_secs(5),
                            state.jobs.wake.notified(),
                        )
                        .await;
                    }
                    Err(error) => {
                        tracing::warn!(worker = index, %error, "could not take a job");
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                }
            }
        });
    }
}

/// Takes the most urgent queued job of someone under their running limit.
async fn claim(state: &AppState) -> Result<Option<sqlx::any::AnyRow>> {
    let max = state.settings().await?.max_jobs_per_user;
    let now = now_ms();
    let row = sqlx::query(
        "UPDATE jobs SET status = 'running', started_at = $1, executor = $2
         WHERE id = (
           SELECT j.id FROM jobs j
           WHERE j.status = 'queued'
             AND (SELECT COUNT(*) FROM jobs r WHERE r.user_id = j.user_id AND r.status = 'running') < $3
           ORDER BY j.priority DESC, j.created_at
           LIMIT 1
         ) AND status = 'queued'
         RETURNING *",
    )
    .bind(now)
    .bind(enum_str(&state.executor_kind()))
    .bind(max)
    .fetch_optional(state.db.pool())
    .await?;
    Ok(row)
}

async fn run(state: &AppState, row: sqlx::any::AnyRow) {
    let job = job_from_row(&row);
    let user_id: String = row.get("user_id");
    let ephemeral: i64 = row.get("ephemeral");
    let publication_id: Option<String> = row.get("publication_id");
    state.events.send(
        Audience::User(user_id.clone()),
        Event::Job { job: job.clone() },
    );

    let token = CancellationToken::new();
    state
        .jobs
        .cancels
        .lock()
        .unwrap()
        .insert(job.id.clone(), token.clone());
    let started = std::time::Instant::now();
    let outcome = tokio::select! {
        result = execute(state, &job, &user_id, publication_id.as_deref()) => result,
        _ = token.cancelled() => Err(Error::gone("canceled")),
    };
    state.jobs.cancels.lock().unwrap().remove(&job.id);
    let compute_ms = started.elapsed().as_millis() as i64;
    let now = now_ms();

    let (status, result, error) = match outcome {
        Ok(value) => (JobStatus::Done, Some(value), None),
        Err(error) if token.is_cancelled() => (JobStatus::Canceled, None, Some(error.message)),
        Err(error) => (JobStatus::Failed, None, Some(error.message)),
    };
    let saved = sqlx::query(
        "UPDATE jobs SET status = $1, result = $2, error = $3, finished_at = $4, compute_ms = $5, progress = NULL
         WHERE id = $6",
    )
    .bind(enum_str(&status))
    .bind(result.as_ref().map(Value::to_string))
    .bind(&error)
    .bind(now)
    .bind(compute_ms)
    .bind(&job.id)
    .execute(state.db.pool())
    .await;
    if let Err(error) = saved {
        tracing::error!(%error, job = job.id, "could not save a job's result");
    }
    if let Some(error) = &error
        && status == JobStatus::Failed
    {
        state
            .db
            .record_error(&format!("job {}", enum_str(&job.kind)), error)
            .await;
    }
    if ephemeral == 1
        && let Some(file_id) = &job.file_id
        && let Err(error) = crate::routes::files::delete_file(state, file_id).await
    {
        tracing::warn!(%error, "could not delete a job's input");
    }

    if let Ok((done, _)) = load(state, &job.id).await {
        state.events.send(
            Audience::User(user_id.clone()),
            Event::Job { job: done.clone() },
        );
        let event = match (status, done.kind) {
            (JobStatus::Done, JobKind::Transcribe | JobKind::Captions) => {
                Some(WebhookEvent::TranscriptionCompleted)
            }
            (JobStatus::Done, JobKind::Summarize) => Some(WebhookEvent::SummaryCompleted),
            (JobStatus::Failed, _) => Some(WebhookEvent::JobFailed),
            _ => None,
        };
        if let Some(event) = event {
            let data = json!({
                "jobId": done.id,
                "kind": done.kind,
                "spaceId": done.space_id,
                "error": done.error,
                "result": if ephemeral == 1 { Value::Null } else { done.result.clone().unwrap_or_default() },
            });
            crate::webhooks::emit(state, &user_id, done.space_id.as_deref(), event, data).await;
        }
    }
    state.jobs.notify_finished(&job.id);
}

async fn execute(
    state: &AppState,
    job: &Job,
    user_id: &str,
    publication_id: Option<&str>,
) -> Result<Value> {
    let settings = state.settings().await?;
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let engine_error = |e: crate::engine::EngineError| Error::unavailable(e.to_string());
    match job.kind {
        JobKind::Transcribe | JobKind::Captions => {
            let file_id = job
                .file_id
                .as_deref()
                .ok_or_else(|| Error::bad_request("no file"))?;
            let mime: String = sqlx::query_scalar("SELECT mime FROM files WHERE id = $1")
                .bind(file_id)
                .fetch_one(state.db.pool())
                .await?;
            let dir = tempfile::tempdir_in(ensure_temp(state).await?)?;
            let source = dir.path().join(format!("input.{}", extension(&mime)));
            crate::routes::files::to_local(state, file_id, &source).await?;
            let audio = if mime.starts_with("video/") {
                crate::publish::extract_audio(state, &source, dir.path()).await?
            } else {
                source
            };
            let audio_mime = if audio.extension().is_some_and(|e| e == "wav") {
                "audio/wav".to_string()
            } else {
                mime
            };
            let options = TranscribeOptions {
                language: job
                    .input
                    .get("language")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                model: job
                    .input
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or(settings.stt_model.clone()),
                prompt: job
                    .input
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            };
            let transcript = engine
                .transcribe(&audio, &audio_mime, &options)
                .await
                .map_err(engine_error)?;
            if job.kind == JobKind::Captions {
                return Ok(json!({ "vtt": to_vtt(&transcript), "transcript": transcript }));
            }
            Ok(serde_json::to_value(transcript)?)
        }
        JobKind::Summarize => {
            let text = job
                .input
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::bad_request("Summaries need input.text."))?;
            let instructions = job
                .input
                .get("instructions")
                .and_then(Value::as_str)
                .unwrap_or("Summarize this meeting for the people who attended: decisions, action items with owners, and open questions. Use Markdown headings and bullet points.");
            let language = job.input.get("language").and_then(Value::as_str);
            let mut system = instructions.to_string();
            if let Some(language) = language {
                system.push_str(&format!(" Write in the language with code {language}."));
            }
            let content = complete(state, &settings, json!({
                "model": job.input.get("model").and_then(Value::as_str).map(str::to_string).or(settings.llm_model.clone()).unwrap_or_default(),
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": text}
                ],
                "stream": false
            }))
            .await?;
            Ok(json!({ "summary": content }))
        }
        JobKind::Chat => {
            let mut request = job
                .input
                .get("request")
                .cloned()
                .ok_or_else(|| Error::bad_request("Chat needs input.request."))?;
            request["stream"] = Value::Bool(false);
            let response = engine.chat(request).await.map_err(engine_error)?;
            Ok(response
                .json()
                .await
                .map_err(|e| Error::unavailable(e.to_string()))?)
        }
        JobKind::Embed => {
            let texts: Vec<String> = job
                .input
                .get("texts")
                .and_then(Value::as_array)
                .map(|t| {
                    t.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .ok_or_else(|| Error::bad_request("Embeddings need input.texts."))?;
            let purpose = match job.input.get("purpose").and_then(Value::as_str) {
                Some("query") => EmbedPurpose::Query,
                _ => EmbedPurpose::Passage,
            };
            let embeddings = engine
                .embed(&texts, purpose, settings.embedding_model.as_deref())
                .await
                .map_err(engine_error)?;
            Ok(json!({ "model": embeddings.model, "vectors": embeddings.vectors }))
        }
        JobKind::Video => {
            let publication_id =
                publication_id.ok_or_else(|| Error::bad_request("no publication"))?;
            crate::publish::process(state, user_id, publication_id).await?;
            Ok(json!({ "publicationId": publication_id }))
        }
    }
}

/// A non-streaming chat completion's text.
pub async fn complete(
    state: &AppState,
    settings: &anlg_server_protocol::ServerSettings,
    mut request: Value,
) -> Result<String> {
    if request
        .get("model")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
        && let Some(model) = &settings.llm_model
    {
        request["model"] = Value::String(model.clone());
    }
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let response: Value = engine
        .chat(request)
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?
        .json()
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    response
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| Error::unavailable("The language model gave no answer."))
}

pub async fn ensure_temp(state: &AppState) -> Result<std::path::PathBuf> {
    let dir = state.config.temp_dir();
    tokio::fs::create_dir_all(&dir).await?;
    Ok(dir)
}

pub fn extension(mime: &str) -> &'static str {
    match mime {
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "m4a",
        "audio/ogg" | "audio/opus" => "ogg",
        "audio/webm" => "webm",
        "audio/flac" => "flac",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "bin",
    }
}

fn vtt_time(ms: i64) -> String {
    let ms = ms.max(0);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

/// WebVTT captions, one cue per segment, long segments split near 7 seconds.
pub fn to_vtt(transcript: &Transcript) -> String {
    let mut out = String::from("WEBVTT\n\n");
    let mut index = 1;
    for segment in &transcript.segments {
        let cues: Vec<(i64, i64, String)> =
            if segment.words.len() > 1 && segment.end_ms - segment.start_ms > 7000 {
                let mut cues = Vec::new();
                let mut start = segment.words[0].start_ms;
                let mut text = Vec::new();
                for word in &segment.words {
                    text.push(word.text.clone());
                    if word.end_ms - start >= 7000 {
                        cues.push((start, word.end_ms, text.join(" ")));
                        text.clear();
                        start = word.end_ms;
                    }
                }
                if !text.is_empty() {
                    cues.push((start, segment.end_ms, text.join(" ")));
                }
                cues
            } else {
                vec![(segment.start_ms, segment.end_ms, segment.text.clone())]
            };
        for (start, end, text) in cues {
            if text.trim().is_empty() {
                continue;
            }
            out.push_str(&format!(
                "{index}\n{} --> {}\n{}\n\n",
                vtt_time(start),
                vtt_time(end.max(start + 1)),
                text.trim().replace("-->", "->")
            ));
            index += 1;
        }
    }
    out
}

/// GPU minutes used this month, for plans that count them.
pub async fn compute_minutes_this_month(state: &AppState, user_id: &str) -> Result<i64> {
    let month_start = {
        let now = now_ms();
        now - now % (30 * 24 * 60 * 60 * 1000)
    };
    let ms: i64 = sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(compute_ms), 0) AS BIGINT) FROM jobs
         WHERE user_id = $1 AND executor = $2 AND finished_at > $3",
    )
    .bind(user_id)
    .bind(enum_str(&ExecutorKind::RunPod))
    .bind(month_start)
    .fetch_one(state.db.pool())
    .await?;
    Ok(ms / 60_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anlg_server_protocol::{TranscriptSegment, TranscriptWord};

    #[test]
    fn captions_split_long_segments_at_word_boundaries() {
        let words: Vec<TranscriptWord> = (0..10)
            .map(|i| TranscriptWord {
                start_ms: i * 1000,
                end_ms: i * 1000 + 900,
                text: format!("w{i}"),
            })
            .collect();
        let transcript = Transcript {
            text: String::new(),
            language: None,
            duration_ms: None,
            segments: vec![TranscriptSegment {
                start_ms: 0,
                end_ms: 9900,
                text: "all".into(),
                speaker: None,
                words,
            }],
            model: None,
        };
        let vtt = to_vtt(&transcript);
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("00:00:00.000 --> 00:00:07.900\nw0 w1 w2 w3 w4 w5 w6 w7"));
        assert!(vtt.contains("w8 w9"));
    }
}
