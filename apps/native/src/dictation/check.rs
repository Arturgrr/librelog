//! What the settings try without dictating: the level of the microphone, and
//! what would be typed for a text.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anlg_dictation_core::RefineReason;
use anlg_dictation_engine::level::{LevelSource, LevelUpdate, MAX_LEVEL_MONITOR};
use futures::{FutureExt as _, future::BoxFuture};
use gpui::SharedString;
use tokio_util::sync::CancellationToken;

use super::{
    Dictation, Trouble,
    refine::{self, Moment},
};
use crate::store::{DictationChoices, DictationWriters, MicrophoneRules, Refining};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gauged {
    /// The loudest of the last moment, from 0 to 1.
    Level(f32),
    /// A dictation has the microphone.
    InUse,
    Failed,
    Ended,
}

/// The microphone is let go of when this is dropped.
pub struct Gauge(Arc<AtomicBool>);

impl Drop for Gauge {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// What would be typed, and why it would be as it was said.
#[derive(Clone, Debug, PartialEq)]
pub struct Tried {
    pub text: String,
    pub notice: Option<SharedString>,
    pub raw: Option<RefineReason>,
    pub deadline: Duration,
}

impl Dictation {
    /// Measures the microphone that a dictation would use, for a minute at most,
    /// and records nothing.
    pub fn gauge(&self, tell: impl Fn(Gauged) + Send + Sync + 'static) -> Gauge {
        let wanted = Arc::new(AtomicBool::new(true));
        let (desk, tell) = (self.desk.clone(), Arc::new(tell));
        let rules = self
            .choices
            .as_ref()
            .map_or_else(MicrophoneRules::default, |it| it.microphone.clone());
        let going = wanted.clone();
        self.runtime.handle().spawn(async move {
            let microphone = desk.microphone(&rules).await;
            if !going.load(Ordering::Relaxed) {
                return;
            }
            let said = tell.clone();
            let opened = tokio::task::spawn_blocking(move || {
                let emit = move |update| {
                    if !going.load(Ordering::Relaxed) {
                        return false;
                    }
                    said(match update {
                        LevelUpdate::Level { peak, .. } => Gauged::Level(peak),
                        LevelUpdate::Ended => Gauged::Ended,
                    });
                    true
                };
                desk.recorder.monitor_level(
                    desk.audio.as_ref(),
                    microphone,
                    emit,
                    MAX_LEVEL_MONITOR,
                )
            });
            match opened.await {
                Ok(Ok(LevelSource::InUse)) => tell(Gauged::InUse),
                Ok(Ok(_)) => {}
                failed => {
                    tracing::warn!(?failed, "the level of the microphone could not be read");
                    tell(Gauged::Failed);
                }
            }
        });
        Gauge(wanted)
    }

    /// Cleans up a text as a dictation of it would be, even with cleanup off.
    pub fn clean_up(&self, text: String) -> BoxFuture<'static, Result<Tried, Trouble>> {
        let (desk, keys) = (self.desk.clone(), self.keys_of_providers.clone());
        let stop = CancellationToken::new();
        let guard = stop.clone().drop_guard();
        let work = self.runtime.handle().spawn(async move {
            let choices = DictationChoices::load(&desk.db, &keys).await?;
            let writers = DictationWriters::load(&desk.db, &keys).await?;
            let refining = Refining {
                cleanup: true,
                voice_edit: false,
                context: false,
                ..choices.refining.clone()
            };
            let deadline = refining.deadline;
            let moment = Moment {
                operation: uuid::Uuid::new_v4().to_string(),
                text,
                terms: anlg_dictation_core::rank_terms(&choices.terms),
                field: None,
                extra: None,
                prompt: None,
                before: None,
            };
            let refined = refine::refine(&desk.here, &writers, refining, moment, &stop).await?;
            Ok(Tried {
                text: refined.text,
                notice: refined.notice,
                raw: refined.raw,
                deadline,
            })
        });
        async move {
            let _guard = guard;
            work.await.unwrap_or(Err(Trouble::Stopped))
        }
        .boxed()
    }
}
