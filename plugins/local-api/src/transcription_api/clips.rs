//! Parts of a meeting's recording, for the CLI and agents to listen to. The
//! CLI has no audio code, so the app cuts them.

use base64::Engine;
use serde::Deserialize;
use sqlx::SqlitePool;
use tauri::Manager;
use tauri_plugin_fs_sync::FsSyncPluginExt;

use super::http::ApiError;

pub(crate) const MAX_CLIPS: usize = 20;
pub(crate) const MAX_CLIP_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClipRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    clips: Vec<ClipRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipError {
    /// Missing, deleted, or sensitive, which never leaves the app.
    NoMeeting,
    /// Deleted, by hand or by the retention setting, or never recorded.
    NoRecording,
    Failed,
}

/// The ranges a request body asks for.
pub(crate) fn parse(body: &[u8]) -> Result<Vec<ClipRange>, ApiError> {
    let Body { clips } = serde_json::from_slice(body).map_err(|_| {
        ApiError::invalid(
            r#"Send {"clips": [{"start_ms": 0, "end_ms": 5000}]}."#,
            Some("clips"),
        )
    })?;
    if clips.is_empty() || clips.len() > MAX_CLIPS {
        return Err(ApiError::invalid(
            format!("Ask for 1 to {MAX_CLIPS} clips."),
            Some("clips"),
        ));
    }
    if clips
        .iter()
        .any(|clip| clip.end_ms <= clip.start_ms || clip.end_ms - clip.start_ms > MAX_CLIP_MS)
    {
        return Err(ApiError::invalid(
            format!("A clip ends after it starts and lasts at most {MAX_CLIP_MS} ms."),
            Some("clips"),
        ));
    }
    Ok(clips)
}

/// Each clip with its range, `data` null for one past the recording's end.
pub(crate) fn answer(ranges: &[ClipRange], clips: &[Vec<u8>]) -> serde_json::Value {
    let clips: Vec<_> = ranges
        .iter()
        .zip(clips)
        .map(|(range, clip)| {
            serde_json::json!({
                "start_ms": range.start_ms,
                "end_ms": range.end_ms,
                "mime_type": "audio/mpeg",
                "data": (!clip.is_empty())
                    .then(|| base64::engine::general_purpose::STANDARD.encode(clip)),
            })
        })
        .collect();
    serde_json::json!({ "clips": clips })
}

pub(crate) async fn cut(
    app: tauri::AppHandle,
    meeting_id: String,
    ranges: Vec<ClipRange>,
) -> Result<Vec<Vec<u8>>, ClipError> {
    let db = app
        .try_state::<tauri_plugin_db::ManagedState>()
        .ok_or(ClipError::Failed)?;
    if !may_leave(db.pool(), &meeting_id).await? {
        return Err(ClipError::NoMeeting);
    }
    let ranges = ranges
        .into_iter()
        .map(|range| (range.start_ms, range.end_ms))
        .collect();
    app.fs_sync()
        .session_audio_clips(&meeting_id, ranges)
        .await
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                return ClipError::NoRecording;
            }
            tracing::warn!(%error, "meeting_clips_failed");
            ClipError::Failed
        })
}

async fn may_leave(pool: &SqlitePool, meeting_id: &str) -> Result<bool, ClipError> {
    sqlx::query_scalar::<_, bool>(
        "SELECT sensitive = 0 AND deleted_at IS NULL FROM sessions WHERE id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .map(|may| may.unwrap_or(false))
    .map_err(|error| {
        tracing::warn!(%error, "meeting_clips_failed");
        ClipError::Failed
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sensitive_deleted_and_unknown_meetings_give_no_audio() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO sessions (id, title) VALUES ('open', 'A');
             INSERT INTO sessions (id, title, sensitive) VALUES ('sensitive', 'B', 1);
             INSERT INTO sessions (id, title, deleted_at) VALUES ('deleted', 'C', '2026-01-01');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        assert_eq!(may_leave(db.pool(), "open").await, Ok(true));
        for id in ["sensitive", "deleted", "../open", ""] {
            assert_eq!(may_leave(db.pool(), id).await, Ok(false), "{id}");
        }
    }

    #[test]
    fn ranges_are_bounded() {
        assert_eq!(
            parse(br#"{"clips":[{"start_ms":1,"end_ms":2}]}"#).unwrap(),
            [ClipRange {
                start_ms: 1,
                end_ms: 2
            }]
        );
        let many = format!(
            r#"{{"clips":[{}]}}"#,
            vec![r#"{"start_ms":1,"end_ms":2}"#; MAX_CLIPS + 1].join(",")
        );
        for body in [
            "",
            r#"{"clips":[]}"#,
            r#"{"clips":[{"start_ms":2,"end_ms":2}]}"#,
            r#"{"clips":[{"start_ms":0,"end_ms":30001}]}"#,
            r#"{"clips":[{"start_ms":-1,"end_ms":2}]}"#,
            &many,
        ] {
            assert!(parse(body.as_bytes()).is_err(), "{body}");
        }
    }
}
