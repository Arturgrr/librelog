use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{oneshot, watch};

use super::clips::{ClipError, ClipRange};
use super::{
    AnnotationRequest, AnnotationRequestState, AppControlOutcome, AppControlRequest,
    DictationControlAbandoned, DictationControlAction, DictationControlOutcome,
    DictationControlRequest, TranscriptionApiJob, TranscriptionApiJobCancelled,
    TranscriptionApiJobOutcome, TranscriptionApiModel, TranscriptionApiSettingsChanged,
};

/// A job longer than this is given up on: the caller gets 504 and the app is
/// told to stop it. A printing dictation waits as long, since it records
/// until it is stopped.
#[cfg(not(test))]
const JOB_TIMEOUT: Duration = Duration::from_secs(30 * 60);
#[cfg(test)]
const JOB_TIMEOUT: Duration = Duration::from_millis(300);
/// How long any other dictation command waits for the app, which answers at
/// once while it listens for commands.
#[cfg(not(test))]
const CONTROL_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(test)]
const CONTROL_TIMEOUT: Duration = Duration::from_millis(300);
/// How long a job nobody waits for keeps its place in the queue while the
/// app stops it, so the next job doesn't start while the model still runs.
#[cfg(not(test))]
const CANCEL_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(test)]
const CANCEL_TIMEOUT: Duration = Duration::from_millis(300);

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
/// What a job keeps until the app has let go of it, such as its place in the
/// queue and its uploaded file.
pub(crate) type Hold = Box<dyn std::any::Any + Send>;

/// What the server transcribes and controls dictation with: the desktop app
/// through [`Bridge`], or a fake in tests.
pub(crate) trait Backend: Send + Sync + 'static {
    /// `hold` is released once the app answers, or once it has stopped a job
    /// nobody waits for any more.
    fn transcribe(
        &self,
        job: TranscriptionApiJob,
        hold: Hold,
    ) -> BoxFuture<TranscriptionApiJobOutcome>;

    fn model(&self) -> Option<TranscriptionApiModel>;

    fn control(&self, request: DictationControlRequest) -> BoxFuture<DictationControlOutcome>;

    fn app_control(&self, request: AppControlRequest) -> BoxFuture<AppControlOutcome>;

    /// Parts of a meeting's recording as MP3s, in the order asked.
    fn meeting_clips(
        &self,
        meeting_id: String,
        ranges: Vec<ClipRange>,
    ) -> BoxFuture<Result<Vec<Vec<u8>>, ClipError>>;

    fn settings_changed(&self, keys: Vec<String>);

    fn data_changed(&self, tables: Vec<String>);

    /// Asks the person for an annotation. False while they record or finish
    /// the one asked for before; one only asked for is replaced.
    fn request_annotation(&self, request: AnnotationRequest) -> bool;

    /// The last request and where it stands.
    fn annotation_request(&self) -> watch::Receiver<Option<RequestStatus>>;
}

pub(crate) type RequestStatus = (String, AnnotationRequestState);

pub(crate) enum BridgeEvent {
    Job(TranscriptionApiJob),
    Cancelled(TranscriptionApiJobCancelled),
    Control(DictationControlRequest),
    ControlAbandoned(DictationControlAbandoned),
    App(AppControlRequest),
    SettingsChanged(TranscriptionApiSettingsChanged),
    DataChanged(Vec<String>),
    Annotation(AnnotationRequest),
}

type Clips =
    Arc<dyn Fn(String, Vec<ClipRange>) -> BoxFuture<Result<Vec<Vec<u8>>, ClipError>> + Send + Sync>;
type Emit = Arc<dyn Fn(BridgeEvent) + Send + Sync>;
type Waiters<T> = Arc<Mutex<HashMap<String, oneshot::Sender<T>>>>;

/// Hands jobs and dictation commands to the desktop app as events and waits
/// for the answer it sends back with `complete_transcription_api_job` or
/// `complete_dictation_control`. The app reports its model with
/// `set_transcription_api_model` once it listens for jobs.
#[derive(Clone)]
pub(crate) struct Bridge {
    emit: Emit,
    pending: Waiters<TranscriptionApiJobOutcome>,
    controls: Waiters<DictationControlOutcome>,
    app: Waiters<AppControlOutcome>,
    model: Arc<Mutex<Option<TranscriptionApiModel>>>,
    annotation: Arc<watch::Sender<Option<RequestStatus>>>,
    clips: Option<Clips>,
}

impl Bridge {
    pub(crate) fn new(emit: impl Fn(BridgeEvent) + Send + Sync + 'static) -> Self {
        Self {
            emit: Arc::new(emit),
            pending: Arc::default(),
            controls: Arc::default(),
            app: Arc::default(),
            model: Arc::default(),
            annotation: Arc::new(watch::Sender::new(None)),
            clips: None,
        }
    }

    /// How the app cuts parts out of a meeting's recording.
    pub(crate) fn with_clips<F>(
        mut self,
        cut: impl Fn(String, Vec<ClipRange>) -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = Result<Vec<Vec<u8>>, ClipError>> + Send + 'static,
    {
        self.clips = Some(Arc::new(move |id, ranges| Box::pin(cut(id, ranges))));
        self
    }

    /// Whether `id` is the request being followed; one that is over stays so.
    pub(crate) fn set_annotation_request(&self, id: &str, state: AnnotationRequestState) -> bool {
        self.annotation.send_if_modified(|current| match current {
            Some((asked, now)) if asked == id && !now.over() => {
                *now = state;
                true
            }
            _ => false,
        })
    }

    pub(crate) fn set_model(&self, model: Option<TranscriptionApiModel>) {
        *self
            .model
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = model;
    }

    /// Whether a job was waiting for this answer.
    pub(crate) fn complete(&self, id: &str, outcome: TranscriptionApiJobOutcome) -> bool {
        answer(&self.pending, id, outcome)
    }

    /// Whether a dictation command was waiting for this answer.
    pub(crate) fn complete_control(&self, id: &str, outcome: DictationControlOutcome) -> bool {
        answer(&self.controls, id, outcome)
    }

    /// Whether an app control request was waiting for this answer.
    pub(crate) fn complete_app(&self, id: &str, outcome: AppControlOutcome) -> bool {
        answer(&self.app, id, outcome)
    }
}

fn answer<T>(waiters: &Waiters<T>, id: &str, outcome: T) -> bool {
    let sender = waiters
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(id);
    sender.is_some_and(|sender| sender.send(outcome).is_ok())
}

/// Tells the app to stop what nobody waits for any more. Whatever it holds
/// stays held until the app answers that it stopped, for at most
/// [`CANCEL_TIMEOUT`].
struct Pending<T: Send + 'static> {
    waiters: Waiters<T>,
    id: String,
    receiver: Option<oneshot::Receiver<T>>,
    abandon: Option<Box<dyn FnOnce() + Send>>,
    hold: Option<Hold>,
}

impl<T: Send + 'static> Drop for Pending<T> {
    fn drop(&mut self) {
        let Some(abandon) = self.abandon.take() else {
            return;
        };
        abandon();
        let forget = {
            let waiters = Arc::clone(&self.waiters);
            let id = std::mem::take(&mut self.id);
            move || {
                waiters
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .remove(&id);
            }
        };
        let (Some(hold), Some(receiver), Ok(runtime)) = (
            self.hold.take(),
            self.receiver.take(),
            tokio::runtime::Handle::try_current(),
        ) else {
            forget();
            return;
        };
        runtime.spawn(async move {
            let _ = tokio::time::timeout(CANCEL_TIMEOUT, receiver).await;
            forget();
            drop(hold);
        });
    }
}

/// Sends the request with `emit` and waits for its answer. `abandon` runs
/// when the wait ends without one, the caller having gone away included.
async fn wait_for<T: Send + 'static>(
    waiters: &Waiters<T>,
    id: String,
    timeout: Duration,
    hold: Option<Hold>,
    emit: impl FnOnce(),
    abandon: impl FnOnce() + Send + 'static,
    unanswered: impl FnOnce(&'static str) -> T,
) -> T {
    let (sender, receiver) = oneshot::channel();
    waiters
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(id.clone(), sender);
    let mut pending = Pending {
        waiters: Arc::clone(waiters),
        id,
        receiver: Some(receiver),
        abandon: Some(Box::new(abandon)),
        hold,
    };
    emit();
    let Some(receiver) = pending.receiver.as_mut() else {
        return unanswered("unavailable");
    };
    match tokio::time::timeout(timeout, receiver).await {
        Ok(Ok(outcome)) => {
            pending.abandon = None;
            outcome
        }
        Ok(Err(_)) => unanswered("unavailable"),
        Err(_) => unanswered("timeout"),
    }
}

impl Backend for Bridge {
    fn transcribe(
        &self,
        job: TranscriptionApiJob,
        hold: Hold,
    ) -> BoxFuture<TranscriptionApiJobOutcome> {
        let bridge = self.clone();
        Box::pin(async move {
            let id = job.id.clone();
            let emit = Arc::clone(&bridge.emit);
            wait_for(
                &bridge.pending,
                job.id.clone(),
                JOB_TIMEOUT,
                Some(hold),
                || (bridge.emit)(BridgeEvent::Job(job)),
                move || emit(BridgeEvent::Cancelled(TranscriptionApiJobCancelled { id })),
                |code| TranscriptionApiJobOutcome::Failed {
                    code: code.into(),
                    message: if code == "timeout" {
                        "The transcription took too long.".into()
                    } else {
                        "Librelog stopped the transcription.".into()
                    },
                },
            )
            .await
        })
    }

    fn model(&self) -> Option<TranscriptionApiModel> {
        self.model
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn control(&self, request: DictationControlRequest) -> BoxFuture<DictationControlOutcome> {
        let bridge = self.clone();
        Box::pin(async move {
            let id = request.id.clone();
            let emit = Arc::clone(&bridge.emit);
            let printing = request.print && request.action == DictationControlAction::Start;
            wait_for(
                &bridge.controls,
                request.id.clone(),
                if printing {
                    JOB_TIMEOUT
                } else {
                    CONTROL_TIMEOUT
                },
                None,
                || (bridge.emit)(BridgeEvent::Control(request)),
                move || {
                    emit(BridgeEvent::ControlAbandoned(DictationControlAbandoned {
                        id,
                    }))
                },
                |code| DictationControlOutcome::Failed {
                    code: code.into(),
                    message: if code == "timeout" && printing {
                        "The dictation took too long.".into()
                    } else {
                        "Librelog's dictation did not answer. Check that dictation is on.".into()
                    },
                },
            )
            .await
        })
    }

    fn app_control(&self, request: AppControlRequest) -> BoxFuture<AppControlOutcome> {
        let bridge = self.clone();
        Box::pin(async move {
            wait_for(
                &bridge.app,
                request.id.clone(),
                CONTROL_TIMEOUT,
                None,
                || (bridge.emit)(BridgeEvent::App(request)),
                || {},
                |code| AppControlOutcome::Failed {
                    code: code.into(),
                    message: "Librelog did not answer.".into(),
                },
            )
            .await
        })
    }

    fn meeting_clips(
        &self,
        meeting_id: String,
        ranges: Vec<ClipRange>,
    ) -> BoxFuture<Result<Vec<Vec<u8>>, ClipError>> {
        match &self.clips {
            Some(cut) => cut(meeting_id, ranges),
            None => Box::pin(std::future::ready(Err(ClipError::Failed))),
        }
    }

    fn settings_changed(&self, keys: Vec<String>) {
        (self.emit)(BridgeEvent::SettingsChanged(
            TranscriptionApiSettingsChanged { keys },
        ));
    }

    fn data_changed(&self, tables: Vec<String>) {
        (self.emit)(BridgeEvent::DataChanged(tables));
    }

    fn request_annotation(&self, request: AnnotationRequest) -> bool {
        let asked = self.annotation.send_if_modified(|current| {
            let under_way = matches!(
                current,
                Some((
                    _,
                    AnnotationRequestState::Recording | AnnotationRequestState::Preparing
                ))
            );
            if !under_way {
                *current = Some((request.id.clone(), AnnotationRequestState::Asked));
            }
            !under_way
        });
        if asked {
            (self.emit)(BridgeEvent::Annotation(request));
        }
        asked
    }

    fn annotation_request(&self) -> watch::Receiver<Option<RequestStatus>> {
        self.annotation.subscribe()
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
                BridgeEvent::Control(request) => format!("control:{}", request.id),
                BridgeEvent::ControlAbandoned(abandoned) => {
                    format!("abandoned:{}", abandoned.id)
                }
                BridgeEvent::App(request) => format!("app:{}", request.id),
                BridgeEvent::SettingsChanged(changed) => {
                    format!("settings:{}", changed.keys.join(","))
                }
                BridgeEvent::DataChanged(tables) => format!("data:{}", tables.join(",")),
                BridgeEvent::Annotation(request) => format!("annotation:{}", request.id),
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
            text: None,
        }
    }

    #[test]
    fn a_request_is_replaced_until_the_person_records_and_stays_over_once_it_is() {
        use AnnotationRequestState::*;
        let (bridge, events) = recording_bridge();
        let ask = |id: &str| {
            bridge.request_annotation(AnnotationRequest {
                id: id.into(),
                message: "Show me the bug".into(),
                from: None,
            })
        };
        assert!(ask("a") && ask("b"));
        assert!(!bridge.set_annotation_request("a", Recording));
        assert!(bridge.set_annotation_request("b", Recording));
        assert!(!ask("c"));
        assert!(bridge.set_annotation_request("b", Declined));
        assert!(!bridge.set_annotation_request("b", Recording));
        assert_eq!(
            *bridge.annotation_request().borrow(),
            Some(("b".into(), Declined))
        );
        assert!(ask("d"));
        assert_eq!(
            *events.lock().unwrap(),
            ["annotation:a", "annotation:b", "annotation:d"]
        );
    }

    #[tokio::test]
    async fn the_apps_answer_reaches_the_waiting_job_and_an_abandoned_one_is_cancelled() {
        let (bridge, events) = recording_bridge();
        let waiting = tokio::spawn(bridge.transcribe(job("a"), Box::new(())));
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

        let abandoned = tokio::spawn(bridge.transcribe(job("b"), Box::new(())));
        tokio::time::sleep(Duration::from_millis(20)).await;
        abandoned.abort();
        let _ = abandoned.await;
        assert_eq!(*events.lock().unwrap(), ["job:a", "job:b", "cancelled:b"]);

        let timed_out = bridge.transcribe(job("c"), Box::new(())).await;
        assert!(
            matches!(timed_out, TranscriptionApiJobOutcome::Failed { code, .. } if code == "timeout")
        );
        assert_eq!(events.lock().unwrap().last().unwrap(), "cancelled:c");
    }

    #[tokio::test]
    async fn a_job_whose_caller_leaves_keeps_its_queue_slot_until_the_app_stops_it() {
        let (bridge, events) = recording_bridge();
        let slot = Arc::new(tokio::sync::Semaphore::new(1));
        let take = || Box::new(Arc::clone(&slot).try_acquire_owned().unwrap()) as Hold;

        let left = tokio::spawn(bridge.transcribe(job("a"), take()));
        tokio::time::sleep(Duration::from_millis(20)).await;
        left.abort();
        let _ = left.await;
        assert_eq!(events.lock().unwrap().last().unwrap(), "cancelled:a");
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(slot.available_permits(), 0);
        let stopped = TranscriptionApiJobOutcome::Failed {
            code: "cancelled".into(),
            message: "Transcription cancelled.".into(),
        };
        assert!(bridge.complete("a", stopped));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(slot.available_permits(), 1);

        let unanswered = tokio::spawn(bridge.transcribe(job("b"), take()));
        tokio::time::sleep(Duration::from_millis(20)).await;
        unanswered.abort();
        let _ = unanswered.await;
        tokio::time::sleep(CANCEL_TIMEOUT / 2).await;
        assert_eq!(slot.available_permits(), 0);
        tokio::time::sleep(CANCEL_TIMEOUT).await;
        assert_eq!(slot.available_permits(), 1);
    }

    #[tokio::test]
    async fn a_printing_dictation_whose_caller_leaves_is_abandoned() {
        let (bridge, events) = recording_bridge();
        let request = DictationControlRequest {
            id: "p".into(),
            action: DictationControlAction::Start,
            print: true,
            microphone: None,
        };
        let waiting = tokio::spawn(bridge.control(request));
        tokio::time::sleep(Duration::from_millis(20)).await;
        waiting.abort();
        let _ = waiting.await;
        assert_eq!(*events.lock().unwrap(), ["control:p", "abandoned:p"]);
        assert!(!bridge.complete_control(
            "p",
            DictationControlOutcome::Failed {
                code: "x".into(),
                message: "y".into(),
            }
        ));
    }
}
