use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::oneshot;

use super::{
    TranscriptionApiJob, TranscriptionApiJobCancelled, TranscriptionApiJobOutcome,
    TranscriptionApiModel,
};

/// A job longer than this is given up on: the caller gets 504 and the app is
/// told to stop it.
#[cfg(not(test))]
const JOB_TIMEOUT: Duration = Duration::from_secs(30 * 60);
#[cfg(test)]
const JOB_TIMEOUT: Duration = Duration::from_millis(300);

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What the server transcribes with: the desktop app through [`Bridge`], or a
/// fake in tests.
pub(crate) trait Backend: Send + Sync + 'static {
    fn transcribe(&self, job: TranscriptionApiJob) -> BoxFuture<TranscriptionApiJobOutcome>;

    fn model(&self) -> Option<TranscriptionApiModel>;
}

pub(crate) enum BridgeEvent {
    Job(TranscriptionApiJob),
    Cancelled(TranscriptionApiJobCancelled),
}

type Emit = Arc<dyn Fn(BridgeEvent) + Send + Sync>;

/// Hands jobs to the desktop app as events and waits for the answer it sends
/// back with `complete_transcription_api_job`. The app reports its model with
/// `set_transcription_api_model` once it listens for jobs.
#[derive(Clone)]
pub(crate) struct Bridge {
    emit: Emit,
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<TranscriptionApiJobOutcome>>>>,
    model: Arc<Mutex<Option<TranscriptionApiModel>>>,
}

impl Bridge {
    pub(crate) fn new(emit: impl Fn(BridgeEvent) + Send + Sync + 'static) -> Self {
        Self {
            emit: Arc::new(emit),
            pending: Arc::default(),
            model: Arc::default(),
        }
    }

    pub(crate) fn set_model(&self, model: Option<TranscriptionApiModel>) {
        *self
            .model
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = model;
    }

    /// Whether a job was waiting for this answer.
    pub(crate) fn complete(&self, id: &str, outcome: TranscriptionApiJobOutcome) -> bool {
        let sender = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(id);
        sender.is_some_and(|sender| sender.send(outcome).is_ok())
    }
}

/// Tells the app to stop a job nobody waits for any more.
struct Pending {
    bridge: Bridge,
    id: String,
    answered: bool,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        self.bridge
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.id);
        (self.bridge.emit)(BridgeEvent::Cancelled(TranscriptionApiJobCancelled {
            id: self.id.clone(),
        }));
    }
}

impl Backend for Bridge {
    fn transcribe(&self, job: TranscriptionApiJob) -> BoxFuture<TranscriptionApiJobOutcome> {
        let bridge = self.clone();
        Box::pin(async move {
            let (sender, receiver) = oneshot::channel();
            bridge
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(job.id.clone(), sender);
            let mut pending = Pending {
                bridge: bridge.clone(),
                id: job.id.clone(),
                answered: false,
            };
            (bridge.emit)(BridgeEvent::Job(job));
            match tokio::time::timeout(JOB_TIMEOUT, receiver).await {
                Ok(Ok(outcome)) => {
                    pending.answered = true;
                    outcome
                }
                Ok(Err(_)) => TranscriptionApiJobOutcome::Failed {
                    code: "unavailable".into(),
                    message: "Librelog stopped the transcription.".into(),
                },
                Err(_) => TranscriptionApiJobOutcome::Failed {
                    code: "timeout".into(),
                    message: "The transcription took too long.".into(),
                },
            }
        })
    }

    fn model(&self) -> Option<TranscriptionApiModel> {
        self.model
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording_bridge() -> (Bridge, Arc<Mutex<Vec<String>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&events);
        let bridge = Bridge::new(move |event| {
            seen.lock().unwrap().push(match event {
                BridgeEvent::Job(job) => format!("job:{}", job.id),
                BridgeEvent::Cancelled(cancelled) => format!("cancelled:{}", cancelled.id),
            });
        });
        (bridge, events)
    }

    fn job(id: &str) -> TranscriptionApiJob {
        TranscriptionApiJob {
            id: id.into(),
            file_path: "/tmp/audio.wav".into(),
            language: None,
            processing: Default::default(),
        }
    }

    #[tokio::test]
    async fn the_apps_answer_reaches_the_waiting_job_and_an_abandoned_one_is_cancelled() {
        let (bridge, events) = recording_bridge();
        let waiting = tokio::spawn(bridge.transcribe(job("a")));
        tokio::task::yield_now().await;
        let outcome = TranscriptionApiJobOutcome::Failed {
            code: "x".into(),
            message: "y".into(),
        };
        while !bridge.complete("a", outcome.clone()) {
            tokio::task::yield_now().await;
        }
        assert_eq!(waiting.await.unwrap(), outcome);
        assert!(!bridge.complete("a", outcome.clone()));

        let abandoned = tokio::spawn(bridge.transcribe(job("b")));
        tokio::time::sleep(Duration::from_millis(20)).await;
        abandoned.abort();
        let _ = abandoned.await;
        assert_eq!(*events.lock().unwrap(), ["job:a", "job:b", "cancelled:b"]);

        let timed_out = bridge.transcribe(job("c")).await;
        assert!(
            matches!(timed_out, TranscriptionApiJobOutcome::Failed { code, .. } if code == "timeout")
        );
        assert_eq!(events.lock().unwrap().last().unwrap(), "cancelled:c");
    }
}
