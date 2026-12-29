//! What programs transcribe through the local API, always with a model of this computer.

use std::{sync::atomic::Ordering, time::Duration};

use anlg_local_api::transcription_api::{
    TranscriptionApiJob, TranscriptionApiJobOutcome as Outcome, TranscriptionApiProcessing,
    TranscriptionApiWord,
};
use tokio_util::sync::CancellationToken;

use super::Desk;
use crate::{
    dictation::{self, Processed},
    i18n::tr,
    models::For,
    store::{self, Settings, SpeechChoice},
    transcriber,
};

const LOOK_AGAIN: Duration = Duration::from_millis(250);

fn failed(code: &str, message: impl Into<String>) -> Outcome {
    Outcome::Failed {
        code: code.into(),
        message: message.into(),
    }
}

/// The model that the settings choose for notes, by its provider and name.
pub fn chosen(settings: &Settings) -> (String, String) {
    (
        settings.text("current_stt_provider"),
        settings.text("current_stt_model"),
    )
}

pub async fn run(desk: Desk, job: TranscriptionApiJob, stop: CancellationToken) -> Outcome {
    tokio::select! {
        biased;
        _ = stop.cancelled() => failed("cancelled", tr("Transcription cancelled.")),
        outcome = answer(&desk, job, &stop) => outcome.unwrap_or_else(|failure| *failure),
    }
}

async fn answer(
    desk: &Desk,
    job: TranscriptionApiJob,
    stop: &CancellationToken,
) -> Result<Outcome, Box<Outcome>> {
    // The person who dictates goes first.
    while desk.dictating.load(Ordering::Relaxed) {
        tokio::time::sleep(LOOK_AGAIN).await;
    }
    let (raw, words, model) = match job.text {
        Some(text) => (text, Vec::new(), String::new()),
        None => hear(desk, &job.file_path, job.language.clone()).await?,
    };
    let processed = if job.processing == TranscriptionApiProcessing::None || raw.is_empty() {
        None
    } else {
        let cleanup = job.processing == TranscriptionApiProcessing::Cleanup;
        let done = dictation::process(&desk.here, &desk.db, &desk.keys, &raw, cleanup, stop).await;
        let done =
            done.map_err(|error| Box::new(failed("transcription_failed", error.to_string())))?;
        Some(done)
    };
    let (text, processing_outcome, processing_reason) = match processed {
        Some(Processed {
            text,
            outcome,
            reason,
        }) => (text, Some(outcome.to_owned()), reason),
        None => (raw.clone(), None, None),
    };
    Ok(Outcome::Done {
        text,
        raw_text: raw,
        words,
        language: job.language,
        model,
        processing_outcome,
        processing_reason,
    })
}

async fn hear(
    desk: &Desk,
    path: &str,
    language: Option<String>,
) -> Result<(String, Vec<TranscriptionApiWord>, String), Box<Outcome>> {
    let wrong = |error: String| Box::new(failed("transcription_failed", error));
    let settings = Settings::load(&desk.db).await;
    let settings = settings.map_err(|error| wrong(error.to_string()))?;
    let (provider, model) = chosen(&settings);
    let Some(local) = store::local_speech(&settings, &provider, &model) else {
        return Err(Box::new(failed(
            "no_local_model",
            tr(
                "Choose an on-device transcription model in Librelog's settings to use the local API.",
            ),
        )));
    };
    if let Err(error) = desk.here.speech(For::Notes, &local).await {
        tracing::warn!(error, "the model of the local API is not here");
        return Err(Box::new(failed(
            "model_unavailable",
            tr(
                "The on-device transcription model isn't ready. Check that it is downloaded in Librelog's settings.",
            ),
        )));
    }
    let choice = SpeechChoice {
        model: Some((provider, model.clone())),
        language: language.or_else(|| Some(String::new())),
    };
    let speech = store::load_dictation_speech(&desk.db, &desk.keys, choice).await;
    let mut speech = speech.map_err(|error| wrong(transcriber::setup_text(&error).to_string()))?;
    // What was sent never leaves this computer.
    speech.fallback = None;
    let id = format!("transcription-api-{}", uuid::Uuid::new_v4());
    let heard = transcriber::hear_words(&desk.here, &id, path, &speech).await;
    let mut heard = heard.map_err(wrong)?;
    heard.sort_by_key(|word| word.start_ms);
    let text: String = heard.iter().map(|word| word.text.as_str()).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = heard
        .into_iter()
        .map(|word| TranscriptionApiWord {
            text: word.text,
            start_ms: word.start_ms as f64,
            end_ms: word.end_ms as f64,
        })
        .collect();
    Ok((text, words, model))
}
