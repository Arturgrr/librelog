//! `librelog meetings doubtful`: what the transcript is unsure of, with its
//! audio cut by the running app.

use std::path::{Path, PathBuf};

use anlg_agent_access::{Doubt, DoubtfulSegment, DoubtfulSegments, DoubtfulSegmentsInput};
use anlg_db_core::Db;
use base64::Engine;

use crate::local_api::LocalApi;
use crate::{Error, Result, output};

/// `clips` names the folder the audio is saved in, and whether files already
/// there are replaced.
pub async fn run(
    db: &Db,
    input: DoubtfulSegmentsInput,
    clips: Option<(LocalApi, PathBuf, bool)>,
    json: bool,
) -> Result<()> {
    let found = anlg_agent_access::doubtful_segments(db.pool(), input).await?;
    let files = match &clips {
        Some((api, dir, force)) => save_clips(api, &found, dir, *force).await?,
        None => vec![None; found.segments.len()],
    };
    output::emit(&if json {
        let mut data = serde_json::json!({
            "meeting_id": &found.meeting_id,
            "confidence_available": found.confidence_available,
            "segments": &found.segments,
        });
        if clips.is_some() {
            for (segment, file) in files.iter().enumerate() {
                data["segments"][segment]["clip"] = serde_json::json!(file);
            }
        }
        output::json("meetings.doubtful", &data, Some(&found.pagination))?
    } else {
        render(&found, &files)
    });
    Ok(())
}

async fn save_clips(
    api: &LocalApi,
    found: &DoubtfulSegments,
    dir: &Path,
    force: bool,
) -> Result<Vec<Option<PathBuf>>> {
    if found.segments.is_empty() {
        return Ok(Vec::new());
    }
    let paths: Vec<_> = found
        .segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            dir.join(format!(
                "{:03}-{}.mp3",
                found.pagination.offset as usize + index + 1,
                clock(segment.start_ms).replace(':', "-")
            ))
        })
        .collect();
    if !force && let Some(taken) = paths.iter().find(|path| path.exists()) {
        return Err(Error::OutputExists(taken.clone()));
    }
    let ranges: Vec<_> = found.segments.iter().map(range).collect();
    let audio = api.meeting_clips(&found.meeting_id, &ranges).await?;
    let failed = |error: String| Error::operation("save the audio", error);
    std::fs::create_dir_all(dir).map_err(|error| failed(error.to_string()))?;
    paths
        .into_iter()
        .zip(audio)
        .map(|(path, audio)| {
            let Some(audio) = audio else { return Ok(None) };
            let audio = base64::engine::general_purpose::STANDARD
                .decode(audio)
                .map_err(|error| failed(error.to_string()))?;
            std::fs::write(&path, audio).map_err(|error| failed(error.to_string()))?;
            Ok(Some(path))
        })
        .collect()
}

pub fn range(segment: &DoubtfulSegment) -> (i64, i64) {
    (segment.start_ms, segment.end_ms)
}

/// `1:02:03`, or `2:03` within the first hour.
pub fn clock(ms: i64) -> String {
    let seconds = ms / 1_000;
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn render(found: &DoubtfulSegments, files: &[Option<PathBuf>]) -> String {
    if !found.confidence_available {
        return "This transcript does not say how sure its model was.".into();
    }
    if found.segments.is_empty() {
        return "No doubtful segments.".into();
    }
    found
        .segments
        .iter()
        .zip(files)
        .map(|(segment, file)| {
            let words = segment
                .words
                .iter()
                .map(|word| format!("{} ({:.2})", word.text, word.confidence))
                .collect::<Vec<_>>()
                .join(", ");
            let doubt = match segment.doubt {
                Doubt::Low => "low",
                Doubt::Unsure => "unsure",
            };
            let mut text = format!(
                "{}  {}: {}\n  {doubt}: {words}",
                clock(segment.start_ms),
                segment.speaker,
                segment.text
            );
            if let Some(file) = file {
                text.push_str(&format!("\n  {}", file.display()));
            }
            text
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_api::tests::{mock_server, write_discovery};

    async fn found() -> (Db, DoubtfulSegmentsInput) {
        let db = Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO sessions (id, title) VALUES ('a b', 'Planning');
             INSERT INTO transcripts (id, session_id, started_at_ms, words_json) VALUES
               ('t', 'a b', 5, '[{"id":"w","text":"maybe","start_ms":61000,"end_ms":61900,"channel":0,"metadata":{"confidence":0.2}}]');"#,
        )
        .execute(db.pool())
        .await
        .unwrap();
        let input = DoubtfulSegmentsInput {
            meeting_id: "a b".into(),
            offset: None,
            limit: None,
        };
        (db, input)
    }

    #[tokio::test]
    async fn the_running_app_cuts_the_audio_and_files_are_not_replaced() {
        let (db, input) = found().await;
        let dir = tempfile::tempdir().unwrap();
        let clip = r#"{"clips":[{"data":"bXAz"}]}"#.to_string();
        let (url, received) = mock_server(vec![(200, clip)]).await;
        let api = LocalApi::from_discovery(&write_discovery(dir.path(), &url, "t")).unwrap();
        let found = anlg_agent_access::doubtful_segments(db.pool(), input)
            .await
            .unwrap();
        let out = dir.path().join("clips");

        let files = save_clips(&api, &found, &out, false).await.unwrap();

        let file = files[0].clone().unwrap();
        assert_eq!(file.file_name().unwrap(), "001-1-00.mp3");
        assert_eq!(std::fs::read(&file).unwrap(), b"mp3");
        let received = received.lock().unwrap().clone();
        assert!(
            received[0].0.starts_with("POST /v1/meetings/a%20b/clips "),
            "{}",
            received[0].0
        );
        assert_eq!(
            String::from_utf8_lossy(&received[0].1),
            r#"{"clips":[{"end_ms":62100,"start_ms":60800}]}"#
        );
        assert!(matches!(
            save_clips(&api, &found, &out, false).await,
            Err(Error::OutputExists(_))
        ));
        assert!(render(&found, &files).contains("low: maybe (0.20)"));
        // The app is gone, and the message says to open it.
        let error = save_clips(&api, &found, &out, true).await.unwrap_err();
        assert!(error.to_string().contains("Open Librelog"), "{error}");
    }
}
