use anlg_annotate_runtime::{Transcript, Word};
use anlg_dictation_core::credits::drop_ghost_text;

use super::*;
use crate::store::{NewText, SpeechChoice};

/// How transcribing a dictation again goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Again {
    Working,
    Failed(SharedString),
}

pub(super) struct Attempt {
    state: Again,
    stopped: Arc<AtomicBool>,
    _work: Task<()>,
}

impl Failure {
    fn dictation_text(&self) -> Option<SharedString> {
        match self {
            Self::NoSpeech => Some(tr("No speech detected. Please try again.")),
            _ => self.text(),
        }
    }
}

impl Transcriber {
    pub fn again(&self, dictation: &str) -> Option<&Again> {
        self.dictations.get(dictation).map(|attempt| &attempt.state)
    }

    /// Transcribes the kept recording of a dictation, which gets the new text.
    pub fn transcribe_dictation(
        &mut self,
        id: String,
        choice: SpeechChoice,
        cx: &mut Context<Self>,
    ) {
        self.stop_dictation(&id, cx);
        let stopped = Arc::new(AtomicBool::new(false));
        let (steps, mut taken) = mpsc::unbounded();
        let link = Arc::new(Link {
            stopped: stopped.clone(),
            steps,
        });
        let store = cx.global::<Store>();
        let (db, folder, keys) = (store.db(), store.profile().to_owned(), self.keys.clone());
        let here = models::here(cx);
        let work = {
            let id = id.clone();
            self.runtime.spawn(async move {
                transcribe(&db, folder, keys, choice, &here, &link, &id).await
            })
        };
        let of = id.clone();
        let work = cx.spawn(async move |this, cx| {
            while let Some(step) = taken.next().await {
                if let Step::Fallback { failed, next } = step {
                    let _ = this.update(cx, |_, cx| say_fallback(&failed, &next, cx));
                }
            }
            let outcome = work
                .await
                .unwrap_or_else(|error| Err(Failure::Other(error.into())));
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(text) => {
                        this.dictations.remove(&of);
                        cx.emit(TranscriberEvent::Dictated { id: of, text });
                    }
                    Err(failure) => {
                        tracing::warn!(%failure, "a dictation was not transcribed");
                        match (failure.dictation_text(), this.dictations.get_mut(&of)) {
                            (Some(text), Some(attempt)) => attempt.state = Again::Failed(text),
                            _ => {
                                this.dictations.remove(&of);
                            }
                        }
                    }
                }
                cx.notify();
            });
        });
        self.dictations.insert(
            id,
            Attempt {
                state: Again::Working,
                stopped,
                _work: work,
            },
        );
        cx.notify();
    }

    pub fn stop_dictation(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(attempt) = self.dictations.remove(id) {
            attempt.stopped.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }
}

/// What a recording says, with a word on each model that fails on the way. The
/// error is what to tell the person, or nothing when nothing was said.
pub async fn hear_dictation(
    here: &Here,
    id: &str,
    path: &str,
    speech: &Speech,
    say: impl Fn(SharedString),
) -> Result<(SpeechModel, String), Option<SharedString>> {
    match hear_and_say((here, For::Dictation), id, path, speech, say).await {
        Ok((model, words)) => Ok((model.clone(), text_of(words))),
        Err(Failure::NoSpeech) => Err(None),
        Err(failure) => {
            tracing::warn!(%failure, "a dictation was not transcribed");
            let text = failure.dictation_text();
            Err(Some(text.unwrap_or_else(|| tr("Transcription failed"))))
        }
    }
}

/// The narration of an annotation, or nothing when nothing was said. The error
/// is as the model says it, for `anlg_annotate_runtime` to tell a busy one.
pub async fn hear_narration(
    here: &Here,
    id: &str,
    path: &str,
    speech: &Speech,
    say: impl Fn(SharedString),
) -> Result<Option<Transcript>, String> {
    let at = |ms: i64| u32::try_from(ms.max(0)).unwrap_or(u32::MAX);
    match hear_and_say((here, For::Annotate), id, path, speech, say).await {
        Ok((model, words)) => {
            let words = words
                .into_iter()
                .map(|word| Word {
                    start_ms: at(word.start_ms),
                    end_ms: at(word.end_ms),
                    text: word.text,
                })
                .collect();
            let provider = Some(model.provider.to_string());
            Ok(Transcript::new(provider, Some(model.model.clone()), words))
        }
        Err(Failure::NoSpeech) => Ok(None),
        Err(failure) => Err(failure.to_string()),
    }
}

/// The words of a file from elsewhere, with one model only. None when nothing was
/// said.
pub async fn hear_words(
    here: &Here,
    id: &str,
    path: &str,
    speech: &Speech,
) -> Result<Vec<anlg_transcript::BatchTranscriptWord>, String> {
    match hear_and_say((here, For::Notes), id, path, speech, |_| {}).await {
        Ok((_, words)) => Ok(words),
        Err(Failure::NoSpeech) => Ok(Vec::new()),
        Err(failure) => Err(failure
            .text()
            .map_or_else(|| failure.to_string(), |text| text.to_string())),
    }
}

async fn hear_and_say<'a>(
    here: (&Here, For),
    id: &str,
    path: &str,
    speech: &'a Speech,
    say: impl Fn(SharedString),
) -> Result<(&'a SpeechModel, Vec<anlg_transcript::BatchTranscriptWord>), Failure> {
    let (steps, mut taken) = mpsc::unbounded();
    let link = Arc::new(Link {
        stopped: Arc::default(),
        steps,
    });
    // Whoever stops waiting for it also stops the model.
    let _stop = StopOnDrop(link.stopped.clone());
    let heard = async { hear_with_any(here, &link, id, (path, &Whose::default()), speech).await };
    let mut heard = std::pin::pin!(heard);
    loop {
        tokio::select! {
            outcome = &mut heard => return outcome,
            Some(step) = taken.next() => {
                if let Step::Fallback { failed, next } = step {
                    say(fallback_text(&failed, &next));
                }
            }
        }
    }
}

struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn text_of(mut words: Vec<anlg_transcript::BatchTranscriptWord>) -> String {
    words.sort_by_key(|word| word.start_ms);
    let text: String = words.iter().map(|word| word.text.as_str()).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn transcribe(
    db: &Db,
    folder: PathBuf,
    keys: Keys,
    choice: SpeechChoice,
    here: &Here,
    link: &Arc<Link>,
    id: &str,
) -> Result<String, Failure> {
    let entry = store::load_dictation(db, id).await?;
    let audio = entry
        .and_then(|entry| entry.audio)
        .ok_or(Failure::Stopped)?;
    let path = store::dictation_audio(&folder, &audio)?;
    let speech = store::load_dictation_speech(db, &keys, choice)
        .await
        .map_err(Failure::Setup)?;
    let recording = path.to_string_lossy();
    let (used, words) = hear_with_any(
        (here, For::Dictation),
        link,
        id,
        (&recording, &Whose::default()),
        &speech,
    )
    .await?;
    let text = text_of(words);
    let spoken = tokio::task::spawn_blocking(move || audio::has_speech(&path).unwrap_or(false));
    let text = drop_ghost_text(&text, spoken.await.unwrap_or(false));
    if text.is_empty() {
        return Err(Failure::NoSpeech);
    }
    let new = NewText {
        text: text.clone(),
        provider: Some(used.provider.to_string()),
        model: Some(used.model.clone()),
    };
    // Stopped while the recording was looked at.
    if link.is_cancelled() {
        return Err(Failure::Stopped);
    }
    store::replace_dictation_text(db, &folder, id, new).await?;
    Ok(text)
}
