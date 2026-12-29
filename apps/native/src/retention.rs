//! Deletes the recordings and transcripts that are older than the person wants
//! to keep, by the rules of `anlg_audio_retention`.

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Duration};

use anlg_audio_retention::{Recordings, SessionAudioLocks};
use anlg_fs_sync_core::{FsSyncCore, audio};
use anlg_meeting_transcripts::expire_session_transcripts;
use futures::{
    StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui::{App, Global, Task};

use crate::{
    preferences::preferences,
    recorder::{RecorderEvent, recorder},
    store::Store,
    transcriber::{TranscriberEvent, transcriber},
};

const SWEEP: Duration = Duration::from_secs(60);
const TRANSCRIPT_SWEEP: Duration = Duration::from_secs(6 * 60 * 60);
pub const TRANSCRIPTS: [(&str, u32); 4] = [
    ("oneWeek", 7),
    ("oneMonth", 30),
    ("threeMonths", 90),
    ("oneYear", 365),
];

struct Question {
    note: String,
    answer: oneshot::Sender<bool>,
}

/// The recordings of this app. What records and transcribes them is on the main
/// thread, so it is asked there.
struct Kept {
    files: Arc<FsSyncCore>,
    waveforms: Store,
    locks: Arc<SessionAudioLocks>,
    questions: mpsc::UnboundedSender<Question>,
}

impl Recordings for Kept {
    type Guard = tokio::sync::OwnedMutexGuard<()>;

    async fn lock(&self, note: &str) -> Self::Guard {
        self.locks.lock(note).await
    }

    async fn is_idle(&self, note: &str) -> bool {
        let (answer, idle) = oneshot::channel();
        let asked = self.questions.unbounded_send(Question {
            note: note.to_owned(),
            answer,
        });
        asked.is_ok() && idle.await.unwrap_or(false)
    }

    fn delete(&self, note: &str) -> Result<bool, String> {
        let folder: PathBuf = self
            .files
            .resolve_session_dir(note)
            .map_err(|error| error.to_string())?;
        let deleted = audio::delete(&folder).map_err(|error| error.to_string())?;
        let _ = std::fs::remove_file(self.waveforms.waveform(note));
        Ok(deleted)
    }
}

pub struct Retention {
    kept: Arc<Kept>,
    /// Marked as sensitive while they were recorded or transcribed.
    waiting: HashSet<String>,
    _answers: Task<()>,
    _sweeps: [Task<()>; 2],
}

impl Global for Retention {}

/// Keeps deleting while the app is open, and right after a recording has its
/// text when no recording is kept.
pub fn install(cx: &mut App) {
    let store = cx.global::<Store>().clone();
    let (questions, mut asked) = mpsc::unbounded::<Question>();
    let kept = Arc::new(Kept {
        files: store.files(),
        locks: store.recording_locks(),
        waveforms: store,
        questions,
    });
    let answers = cx.spawn(async move |cx| {
        while let Some(question) = asked.next().await {
            let idle = cx.update(|cx| is_idle(&question.note, cx));
            let _ = question.answer.send(idle);
        }
    });
    let sweeping = kept.clone();
    let recordings = cx.spawn(async move |cx| {
        loop {
            let sweep = cx.update(|cx| {
                delete_waiting(cx);
                sweep(sweeping.clone(), cx)
            });
            sweep.await;
            cx.background_executor().timer(SWEEP).await;
        }
    });
    let transcripts = cx.spawn(async move |cx| {
        loop {
            cx.update(expire_transcripts);
            cx.background_executor().timer(TRANSCRIPT_SWEEP).await;
        }
    });
    cx.set_global(Retention {
        kept,
        waiting: HashSet::new(),
        _answers: answers,
        _sweeps: [recordings, transcripts],
    });
    cx.subscribe(&transcriber(cx), |_, event, cx| {
        if let TranscriberEvent::Done { note, .. } = event {
            processed(note.clone(), cx);
        }
    })
    .detach();
    cx.subscribe(&recorder(cx), |_, event, cx| {
        if let RecorderEvent::Transcribed { note, .. } = event {
            processed(note.clone(), cx);
        }
    })
    .detach();
    let mut chosen = preferences(cx)
        .read(cx)
        .settings()
        .text("transcript_retention");
    cx.observe(&preferences(cx), move |preferences, cx| {
        let now = preferences.read(cx).settings().text("transcript_retention");
        if now != chosen {
            chosen = now;
            expire_transcripts(cx);
        }
    })
    .detach();
}

fn is_idle(note: &str, cx: &App) -> bool {
    !recorder(cx).read(cx).holds(note) && transcriber(cx).read(cx).progress(note).is_none()
}

fn sweep(kept: Arc<Kept>, cx: &mut App) -> Task<()> {
    let work = cx.global::<Store>().spawn(move |db| async move {
        if let Err(error) = anlg_audio_retention::sweep(&*kept, db.pool()).await {
            tracing::warn!(error, "could not delete the old recordings");
        }
        if let Err(error) = anlg_audio_retention::sweep_sensitive(&*kept, db.pool()).await {
            tracing::warn!(
                error,
                "could not delete the recordings of the sensitive meetings"
            );
        }
    });
    cx.spawn(async move |_| {
        let _ = work.await;
    })
}

/// Deletes the recording of a note that was marked as sensitive, now or when it
/// isn't recorded or transcribed any more. Whether it is now.
pub fn forget_recording(note: String, cx: &mut App) -> bool {
    let now = is_idle(&note, cx);
    if cx.has_global::<Retention>() {
        cx.global_mut::<Retention>().waiting.insert(note);
        delete_waiting(cx);
    }
    now
}

fn delete_waiting(cx: &mut App) {
    if !cx.has_global::<Retention>() {
        return;
    }
    let waiting = cx.global::<Retention>().waiting.clone();
    for note in waiting
        .into_iter()
        .filter(|note| is_idle(note, cx))
        .collect::<Vec<_>>()
    {
        let retention = cx.global_mut::<Retention>();
        retention.waiting.remove(&note);
        let kept = retention.kept.clone();
        cx.global::<Store>().spawn(move |db| async move {
            let deleted =
                anlg_audio_retention::delete_sensitive(&*kept, db.pool(), &note, false).await;
            if let Err(error) = deleted {
                tracing::warn!(
                    error,
                    "could not delete the recording of a sensitive meeting"
                );
            }
        });
    }
}

fn processed(note: String, cx: &mut App) {
    delete_waiting(cx);
    let kept = cx.global::<Retention>().kept.clone();
    cx.global::<Store>().spawn(move |db| async move {
        let deleted = match anlg_audio_retention::delete_processed(&*kept, db.pool(), &note).await {
            Ok(false) => {
                anlg_audio_retention::delete_sensitive(&*kept, db.pool(), &note, true).await
            }
            done => done,
        };
        if let Err(error) = deleted {
            tracing::warn!(error, "could not delete a recording that has its text");
        }
    });
}

fn expire_transcripts(cx: &mut App) {
    let chosen = preferences(cx)
        .read(cx)
        .settings()
        .text("transcript_retention");
    let Some((_, days)) = TRANSCRIPTS.into_iter().find(|(name, _)| *name == chosen) else {
        return;
    };
    cx.global::<Store>().spawn(move |db| async move {
        if let Err(error) = expire_session_transcripts(db.pool(), days).await {
            tracing::warn!(error, "could not delete the old transcripts");
        }
    });
}

/// Deletes the recordings of notes older than `days` that have their
/// transcript, and says how many.
pub fn delete_older_than(days: u32, cx: &mut App) -> tokio::task::JoinHandle<Result<u32, String>> {
    let kept = cx.global::<Retention>().kept.clone();
    cx.global::<Store>().spawn(move |db| async move {
        anlg_audio_retention::delete_older_than(&*kept, db.pool(), days).await
    })
}
