//! Types the words of the live preview in the field as they come, one edit after
//! the other. The newest words take the place of the ones that wait.

use std::sync::{Arc, Mutex, PoisonError};

use anlg_dictation_engine::insertion::LiveTypingEnd;
use tokio::{sync::watch, task::JoinHandle};

use super::desktop::Desktop;

/// The words that are sure, and the ones that may still change.
type Words = (String, String);

pub struct LiveTyper {
    token: String,
    desktop: Arc<dyn Desktop>,
    words: watch::Sender<Option<Words>>,
    typing: Mutex<Option<JoinHandle<()>>>,
}

impl LiveTyper {
    /// Has to be called in a runtime.
    pub fn new(token: String, desktop: Arc<dyn Desktop>) -> Self {
        let (words, mut heard) = watch::channel(Some(Words::default()));
        let typing = tokio::spawn({
            let (token, desktop) = (token.clone(), desktop.clone());
            async move {
                while heard.changed().await.is_ok() {
                    let Some((sure, unsure)) = heard.borrow_and_update().clone() else {
                        return;
                    };
                    if !desktop.type_live(token.clone(), sure, unsure).await {
                        return;
                    }
                }
            }
        });
        Self {
            token,
            desktop,
            words,
            typing: Mutex::new(Some(typing)),
        }
    }

    pub fn type_words(&self, sure: &str, unsure: &str) {
        self.words.send_if_modified(|words| {
            let goes_on = words.is_some();
            if goes_on {
                *words = Some((sure.to_owned(), unsure.to_owned()));
            }
            goes_on
        });
    }

    /// Puts `text` in the place of what was typed, or takes that away. Nothing
    /// when it ended before.
    pub async fn finish(&self, text: Option<String>) -> Option<LiveTypingEnd> {
        let typing = self
            .typing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        self.words.send_replace(None);
        let _ = typing.await;
        Some(self.desktop.finish_live(self.token.clone(), text).await)
    }
}
