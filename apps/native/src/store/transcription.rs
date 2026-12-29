use std::path::PathBuf;

use anlg_db_core::Db;
use anlg_meeting_runtime::{AfterStopAction, MeetingProgress, SummaryMode, meeting_outcome};
use anlg_meeting_transcripts::{
    LiveTranscriptTarget, SaveBatchTranscriptOutcome, SaveBatchTranscriptRequest,
    save_batch_transcript, settle_live_transcript,
};
use anlg_transcript::{
    BatchTranscriptPromotion, BatchTranscriptWord, ChannelProfile, StoredSpeakerHint,
    StoredTranscriptWord,
};
use anlg_transcription_core::listener2::{BatchProvider, parse_subtitle_from_path};
use serde_json::json;
use uuid::Uuid;

use super::{
    LiveSpeech, Speech, SpeechModel, now, owner, separate::Unseparated, speech::load_spelling,
};

/// What tells voices apart, as the current app names it.
pub const SEPARATOR: &str = "local-diarization";

/// The part of a note's recording that was just recorded, in milliseconds since
/// 1970.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    pub began: u64,
    pub ended: u64,
    /// How much of the file was there before.
    pub offset: u64,
    /// The transcript written while it was recorded.
    pub live: Option<String>,
    /// The note had a transcript of an earlier recording.
    pub had_transcript: bool,
    /// The microphone only heard the person, who had headphones on.
    pub isolated: bool,
}

impl Capture {
    /// What the summary of the note needs now that the transcript has all of the
    /// recording, which was `repaired` when it was transcribed again.
    pub fn summary(&self, repaired: bool) -> Option<SummaryMode> {
        let progress = MeetingProgress {
            action: if repaired {
                AfterStopAction::BatchThenEnhance
            } else {
                AfterStopAction::EnhanceOnly
            },
            repaired,
            summary_pending: None,
            transcript_touched: self.live.is_some(),
            had_transcript: self.had_transcript,
            transcript_write_failed: false,
            has_audio: true,
            retain_audio: true,
            recovered: false,
            chunked_audio: false,
            needs_batch_repair: false,
            refresh_summary: false,
            summary_scheduled: false,
        };
        meeting_outcome(&progress).summary
    }
}

/// Whether a note has a transcript `besides` one of them.
pub async fn has_transcript(db: &Db, note: &str, besides: Option<&str>) -> anyhow::Result<bool> {
    let found = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM transcripts
         WHERE session_id = ? AND id IS NOT ? AND deleted_at IS NULL)",
    );
    Ok(found.bind(note).bind(besides).fetch_one(db.pool()).await?)
}

#[derive(Debug, PartialEq)]
pub enum Saved {
    /// With the transcript that it became.
    Yes(Option<String>),
    /// All that was heard was already there before this recording.
    NothingNew,
    /// So much less than what the note has that it was left as it is.
    MuchLess,
}

/// The transcript that a recording which `began` then writes as it goes.
pub async fn live_transcript(
    db: &Db,
    speech: &LiveSpeech,
    began: u64,
) -> anyhow::Result<LiveTranscriptTarget> {
    Ok(LiveTranscriptTarget {
        transcript_id: Uuid::new_v4().to_string(),
        owner_user_id: owner(db).await?,
        created_at: now(),
        started_at_ms: i64::try_from(began)?,
        memo: String::new(),
        provider: Some(speech.provider.clone()),
        model: Some(speech.model.model.clone()),
    })
}

/// Finishes the transcript of a recording that ended.
pub async fn settle_live(db: &Db, note: &str, transcript: &str, ended: u64) -> anyhow::Result<()> {
    let (vocabulary, fuzzy) = load_spelling(db).await?;
    settle_live_transcript(db.pool(), transcript, &vocabulary, fuzzy)
        .await
        .map_err(anyhow::Error::msg)?;
    end_meeting(db, note, transcript, ended).await
}

/// Notes that the recording has nothing more to give to the transcript.
pub async fn text_is_complete(db: &Db, note: &str) -> anyhow::Result<()> {
    let mut connection = db.pool().acquire().await?;
    anlg_db_app::mark_session_audio_transcription_complete(&mut connection, note).await?;
    Ok(())
}

/// What was heard as a transcript keeps it: its words, and who says each.
fn stored(
    heard: &[BatchTranscriptWord],
    provider: &str,
) -> anyhow::Result<(Vec<StoredTranscriptWord>, Vec<StoredSpeakerHint>)> {
    let (mut words, mut hints) = (Vec::new(), Vec::new());
    for word in heard {
        let id = Uuid::new_v4().to_string();
        if let Some(speaker) = word.speaker_index {
            let voice = json!({
                "provider": provider,
                "channel": word.channel,
                "speaker_index": speaker,
            });
            hints.push(StoredSpeakerHint {
                id: Uuid::new_v4().to_string(),
                word_id: Some(id.clone()),
                hint_type: "provider_speaker_index".into(),
                value: voice.to_string().into(),
            });
        }
        words.push(StoredTranscriptWord {
            id,
            text: Some(word.text.clone()),
            start_ms: Some(word.start_ms as f64),
            end_ms: Some(word.end_ms as f64),
            channel: Some(word.channel.into()),
            speaker: None,
            metadata: Some(serde_json::to_string(&word.metadata)?.into()),
        });
    }
    Ok((words, hints))
}

/// Puts who says each word in the place of a transcript, which keeps its words.
pub async fn save_separation(
    db: &Db,
    note: &str,
    of: &Unseparated,
    heard: &[BatchTranscriptWord],
) -> anyhow::Result<Saved> {
    let provider = BatchProvider::LocalDiarization.to_string();
    let (mut words, mut hints) = stored(heard, &provider)?;
    let ids = of.keep_words(&mut words);
    for hint in &mut hints {
        if let Some(id) = hint.word_id.as_ref().and_then(|id| ids.get(id)) {
            hint.word_id = Some(id.clone());
        }
    }
    let (vocabulary, fuzzy) = load_spelling(db).await?;
    let request = SaveBatchTranscriptRequest {
        session_id: note.to_owned(),
        transcript_id: Some(Uuid::new_v4().to_string()),
        owner_user_id: owner(db).await?,
        created_at: now(),
        started_at: of.started_at,
        memo: String::new(),
        provider,
        model: SEPARATOR.into(),
        words,
        hints,
        promotion: BatchTranscriptPromotion::CurrentCapture {
            audio_offset_ms: 0.,
            replace_transcript_id: Some(of.transcript.clone()),
            started_at: of.started_at,
        },
        mark_audio_complete: true,
        vocabulary,
        fuzzy,
        keep_version: false,
    };
    save(db, request).await
}

async fn save(db: &Db, request: SaveBatchTranscriptRequest) -> anyhow::Result<Saved> {
    let saved = save_batch_transcript(db.pool(), request).await;
    Ok(match saved.map_err(anyhow::Error::msg)? {
        SaveBatchTranscriptOutcome::Saved { transcript_id } => Saved::Yes(transcript_id),
        SaveBatchTranscriptOutcome::EmptyCurrentCapture => Saved::NothingNew,
        SaveBatchTranscriptOutcome::Truncated => Saved::MuchLess,
    })
}

/// Writes what a model heard into the note. All the recording takes the place of
/// what the note had, which stays as an earlier version; a `capture` is added
/// to it.
pub async fn save_transcription(
    db: &Db,
    note: &str,
    model: &SpeechModel,
    speech: &Speech,
    heard: &[BatchTranscriptWord],
    capture: Option<Capture>,
) -> anyhow::Result<Saved> {
    let provider = model.provider.to_string();
    let (words, hints) = stored(heard, &provider)?;
    let has_transcript = has_transcript(db, note, None).await?;
    let started_at = match &capture {
        Some(capture) if has_transcript => capture.began,
        Some(capture) => capture.began.saturating_sub(capture.offset),
        None => chrono::Utc::now().timestamp_millis().max(0) as u64,
    } as f64;
    let promotion = match &capture {
        Some(capture) if has_transcript => BatchTranscriptPromotion::CurrentCapture {
            audio_offset_ms: capture.offset as f64,
            replace_transcript_id: capture.live.clone(),
            started_at,
        },
        _ => BatchTranscriptPromotion::WholeSession,
    };
    let request = SaveBatchTranscriptRequest {
        session_id: note.to_owned(),
        transcript_id: Some(Uuid::new_v4().to_string()),
        owner_user_id: owner(db).await?,
        created_at: now(),
        started_at,
        memo: String::new(),
        provider,
        model: model.model.clone(),
        words,
        hints,
        promotion,
        mark_audio_complete: true,
        vocabulary: speech.vocabulary.clone(),
        fuzzy: speech.fuzzy,
        keep_version: true,
    };
    let saved = save(db, request).await?;
    if let (Saved::Yes(Some(transcript)), Some(capture)) = (&saved, capture) {
        end_meeting(db, note, transcript, capture.ended).await?;
    }
    Ok(saved)
}

/// Adds a transcript that was written elsewhere, from a file of subtitles. Says
/// whether it had words.
pub async fn import_subtitles(db: &Db, note: &str, file: PathBuf) -> anyhow::Result<bool> {
    let subtitles = tokio::task::spawn_blocking(move || {
        parse_subtitle_from_path(&file).map_err(|error| anyhow::anyhow!("{error}"))
    });
    let words: Vec<_> = subtitles
        .await??
        .tokens
        .into_iter()
        .map(|token| StoredTranscriptWord {
            id: Uuid::new_v4().to_string(),
            text: Some(token.text),
            start_ms: Some(token.start_time as f64),
            end_ms: Some(token.end_time as f64),
            channel: Some((ChannelProfile::MixedCapture as i32).into()),
            speaker: None,
            metadata: None,
        })
        .collect();
    if words.is_empty() {
        return Ok(false);
    }
    let now = now();
    sqlx::query(
        "INSERT INTO transcripts (
           id, workspace_id, owner_user_id, session_id, source, started_at_ms,
           words_json, speaker_hints_json, created_at, updated_at
         )
         SELECT ?, workspace_id, owner_user_id, id, 'subtitle_import', ?, ?, '[]', ?, ?
         FROM sessions WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(chrono::Utc::now().timestamp_millis())
    .bind(serde_json::to_string(&words)?)
    .bind(&now)
    .bind(&now)
    .bind(note)
    .execute(db.pool())
    .await?;
    Ok(true)
}

/// When the meeting was, now that its last recording has a transcript.
async fn end_meeting(db: &Db, note: &str, transcript: &str, ended: u64) -> anyhow::Result<()> {
    let ended = i64::try_from(ended)?;
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(
        "UPDATE transcripts SET ended_at_ms = ?, updated_at = ?
         WHERE id = ? AND deleted_at IS NULL AND started_at_ms <= ?",
    )
    .bind(ended)
    .bind(now())
    .bind(transcript)
    .bind(ended)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "UPDATE sessions SET
           started_at = CASE WHEN started_at <> '' THEN started_at ELSE
             (SELECT strftime('%Y-%m-%dT%H:%M:%fZ', MIN(started_at_ms) / 1000.0, 'unixepoch')
              FROM transcripts WHERE session_id = sessions.id AND deleted_at IS NULL) END,
           ended_at =
             (SELECT strftime('%Y-%m-%dT%H:%M:%fZ', MAX(ended_at_ms) / 1000.0, 'unixepoch')
              FROM transcripts WHERE session_id = sessions.id AND deleted_at IS NULL),
           updated_at = ?
         WHERE id = ? AND deleted_at IS NULL
           AND EXISTS (SELECT 1 FROM transcripts WHERE id = ? AND ended_at_ms = ?)",
    )
    .bind(now())
    .bind(note)
    .bind(transcript)
    .bind(ended)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, load_transcript};

    #[test]
    fn subtitles_become_a_transcript() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let file = folder.path().join("call.srt");
        let text = "1\n00:00:01,000 --> 00:00:02,500\nGood morning.\n\n2\n00:00:03,000 --> 00:00:04,000\nBye.\n";
        std::fs::write(&file, text).unwrap();
        store.block_on(|db| async move {
            sqlx::query("INSERT INTO sessions (id, title, owner_user_id) VALUES ('n', 'N', 'me')")
                .execute(db.pool())
                .await
                .unwrap();
            assert!(import_subtitles(&db, "n", file).await.unwrap());
            let transcript = load_transcript(&db, "n", false, "en").await.unwrap();
            let said: Vec<_> = transcript.turns.iter().map(|turn| &*turn.text).collect();
            assert_eq!(said.join(" "), "Good morning. Bye.");
        });
    }
}
