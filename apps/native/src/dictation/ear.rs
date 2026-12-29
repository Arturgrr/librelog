//! Hears the person for another part of the app, such as the chat, with the
//! microphone and the models of the settings. Nothing that it records is kept.

use std::sync::{Arc, atomic::Ordering};

use anlg_dictation_core::credits::drop_ghost_text;
use anlg_dictation_engine::{
    insertion::field::DictationField,
    preview::RecordingUpdate,
    recorder::{Feedback, Meter},
    speech::Speech as Spoken,
    voice_turn::VoiceTurn,
};
use futures::channel::{
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
    oneshot,
};
use futures::{FutureExt as _, StreamExt as _, future::BoxFuture};
use gpui::SharedString;
use tokio_util::sync::CancellationToken;

use super::{
    Trouble,
    job::Desk,
    refine::{self, Moment, Refined},
};
use crate::{
    i18n::tr,
    store::{
        self, DictationChoices, DictationWriters, Keys, MicrophoneRules, Refining, SpeechChoice,
        SpeechError,
    },
    transcriber,
};

/// Whose model transcribes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Dictation,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hears {
    /// Someone began to talk.
    Speech,
    /// The microphone stopped, or they were quiet for long enough.
    End,
    /// A dictation took the microphone, and what was heard is gone.
    Yielded,
    Muted,
}

pub type Tell = Box<dyn Fn(Hears) + Send + Sync>;

#[derive(Default)]
pub struct Listening {
    /// For a conversation, which records only from when someone talks.
    pub turn: Option<VoiceTurn>,
    /// How long they are quiet when they are done.
    pub silence: Option<std::time::Duration>,
    pub meter: Option<Meter>,
}

/// What was said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub text: String,
    /// The microphone failed on the way.
    pub interrupted: bool,
}

/// What the words are for when they are refined.
#[derive(Default)]
pub struct Aim {
    /// The text that they are to change.
    pub selection: Option<String>,
    /// What is written before them.
    pub before: Option<String>,
}

enum Order {
    Listen(Listening, Tell, oneshot::Sender<Result<(), SharedString>>),
    Cancel,
    Take(Model, oneshot::Sender<Result<Words, Trouble>>),
}

/// The microphone is opened and closed in the order that this is asked, and
/// closed when it is dropped.
#[derive(Clone)]
pub struct Ear {
    orders: UnboundedSender<Order>,
    desk: Arc<Desk>,
    runtime: tokio::runtime::Handle,
    keys: Keys,
}

impl Ear {
    pub(super) fn new(
        desk: Arc<Desk>,
        runtime: tokio::runtime::Handle,
        keys: Keys,
        microphone: MicrophoneRules,
    ) -> Self {
        let (orders, asked) = unbounded();
        let work = Work {
            owner: format!("ear-{}", uuid::Uuid::new_v4()),
            desk: desk.clone(),
            keys: keys.clone(),
            microphone,
        };
        runtime.spawn(work.follow(asked));
        Self {
            orders,
            desk,
            runtime,
            keys,
        }
    }

    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.runtime
    }

    /// Opens the microphone. The error is what to tell the person.
    pub fn listen(
        &self,
        listening: Listening,
        tell: Tell,
    ) -> BoxFuture<'static, Result<(), SharedString>> {
        let (done, opened) = oneshot::channel();
        let _ = self
            .orders
            .unbounded_send(Order::Listen(listening, tell, done));
        async { opened.await.unwrap_or_else(|_| Err(gone())) }.boxed()
    }

    /// Closes the microphone and throws away what it heard.
    pub fn cancel(&self) {
        let _ = self.orders.unbounded_send(Order::Cancel);
    }

    /// Closes the microphone and transcribes what it heard, until this is
    /// dropped.
    pub fn take(&self, model: Model) -> BoxFuture<'static, Result<Words, Trouble>> {
        let (done, heard) = oneshot::channel();
        let _ = self.orders.unbounded_send(Order::Take(model, done));
        async { heard.await.unwrap_or(Err(Trouble::Stopped)) }.boxed()
    }

    /// The words as the settings say that a dictation is written.
    pub fn refine(&self, text: String, aim: Aim) -> BoxFuture<'static, Result<Refined, Trouble>> {
        let (desk, keys) = (self.desk.clone(), self.keys.clone());
        let stop = CancellationToken::new();
        let guard = stop.clone().drop_guard();
        let work = self.runtime.spawn(async move {
            let choices = DictationChoices::load(&desk.db, &keys).await?;
            let writers = DictationWriters::load(&desk.db, &keys).await?;
            let refining = Refining {
                voice_edit: choices.refining.voice_edit && aim.selection.is_some(),
                ..choices.refining.clone()
            };
            let field = aim.selection.map(|selection| DictationField {
                selection: Some(selection),
                fingerprint: Some("chat".into()),
                ..Default::default()
            });
            let moment = Moment {
                operation: uuid::Uuid::new_v4().to_string(),
                text,
                terms: Vec::new(),
                field: field.as_ref(),
                extra: None,
                prompt: None,
                before: aim.before.filter(|_| refining.context),
            };
            refine::refine(&desk.here, &writers, refining, moment, &stop).await
        });
        async move {
            let _guard = guard;
            work.await.unwrap_or(Err(Trouble::Stopped))
        }
        .boxed()
    }

    /// The person talks with the app, so no phrase starts a dictation.
    pub fn converse(&self, on: bool) {
        self.desk.conversing.store(on, Ordering::Relaxed);
        self.desk.look_again.notify_one();
    }
}

fn gone() -> SharedString {
    tr("Could not start voice input")
}

struct Work {
    owner: String,
    desk: Arc<Desk>,
    keys: Keys,
    microphone: MicrophoneRules,
}

impl Work {
    async fn follow(self, mut asked: UnboundedReceiver<Order>) {
        while let Some(order) = asked.next().await {
            match order {
                Order::Listen(listening, tell, done) => {
                    // Nobody waits for it any more.
                    if done.is_canceled() {
                        continue;
                    }
                    let opened = self.open(listening, tell).await;
                    if done.send(opened).is_err() {
                        self.close().await;
                    }
                }
                Order::Cancel => self.close().await,
                Order::Take(model, done) => self.take(model, done).await,
            }
        }
        self.close().await;
    }

    async fn close(&self) {
        if let Err(error) = self.desk.recorder.cancel(&self.owner).await {
            tracing::debug!(%error, "there was nothing to stop hearing");
        }
    }

    async fn open(&self, listening: Listening, tell: Tell) -> Result<(), SharedString> {
        let microphone = self.desk.microphone(&self.microphone).await;
        let updates = Arc::new(move |update| {
            match update {
                RecordingUpdate::SpeechStarted => tell(Hears::Speech),
                RecordingUpdate::Silence
                | RecordingUpdate::TimeLimit
                | RecordingUpdate::Interrupted => tell(Hears::End),
                RecordingUpdate::Yielded => tell(Hears::Yielded),
                RecordingUpdate::MicrophoneSilent => tell(Hears::Muted),
                _ => {}
            }
            true
        });
        self.desk
            .recorder
            .start_with_feedback(
                self.desk.audio.clone(),
                microphone,
                self.owner.clone(),
                Feedback {
                    updates: Some(updates),
                    meter: listening.meter,
                    silence_stop: listening.silence,
                    voice_turn: listening.turn,
                    ..Default::default()
                },
            )
            .map_err(|error| Trouble::from_engine(error.to_string()).text())
    }

    async fn take(&self, model: Model, mut done: oneshot::Sender<Result<Words, Trouble>>) {
        let recorded = match self.desk.recorder.stop(&self.owner).await {
            Ok(recorded) => recorded,
            Err(error) => {
                let _ = done.send(Err(Trouble::from_engine(error.to_string())));
                return;
            }
        };
        let (desk, keys) = (self.desk.clone(), self.keys.clone());
        tokio::spawn(async move {
            let path = recorded.file_path;
            let words = async {
                // Models make words out of a noise.
                if recorded.speech == Spoken::None {
                    return Err(Trouble::NothingHeard);
                }
                let sure = recorded.speech == Spoken::Detected;
                let text = drop_ghost_text(&hear(&desk, &keys, &path, model).await?, sure);
                if text.is_empty() {
                    return Err(Trouble::NothingHeard);
                }
                Ok(Words {
                    text,
                    interrupted: recorded.interrupted,
                })
            };
            let heard = tokio::select! {
                heard = words => Some(heard),
                () = done.cancellation() => None,
            };
            discard(&desk, path.clone());
            if let Some(heard) = heard {
                let _ = done.send(heard);
            }
        });
    }
}

fn discard(desk: &Desk, path: String) {
    if let Err(error) = desk.recorder.discard(path) {
        tracing::warn!(%error, "a temporary recording stays");
    }
}

async fn hear(desk: &Desk, keys: &Keys, path: &str, model: Model) -> Result<String, Trouble> {
    let choice = SpeechChoice::default();
    let speech = match model {
        Model::Dictation => store::load_dictation_speech(&desk.db, keys, choice).await,
        Model::Notes => store::load_speech(&desk.db, keys, "", &choice).await,
    };
    let mut speech = speech.map_err(|error| {
        Trouble::Said(match error {
            SpeechError::NotSetUp => tr(
                "STT connection is not available. Please configure your speech-to-text provider.",
            ),
            error => transcriber::setup_text(&error),
        })
    })?;
    if model == Model::Notes {
        speech.keywords.clear();
        speech.speakers = Some(1);
    }
    // Shorter to send, and without a long silence for the model to fill in.
    let shorter = desk.recorder.skip_long_pauses(path).ok().flatten();
    let id = uuid::Uuid::new_v4().to_string();
    let say = |text| desk.tell(super::Message::Say(text));
    let heard = transcriber::hear_dictation(
        &desk.here,
        &id,
        shorter.as_deref().unwrap_or(path),
        &speech,
        say,
    )
    .await;
    if let Some(shorter) = shorter {
        discard(desk, shorter);
    }
    let (_, text) = heard.map_err(|text| text.map_or(Trouble::NothingHeard, Trouble::Said))?;
    Ok(text)
}
