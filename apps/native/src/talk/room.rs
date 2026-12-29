use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use anlg_dictation_core::{Replacement, apply_replacements};
use anlg_dictation_engine::{language::dictation_language, voice_turn::VoiceTurn};
use futures::{FutureExt as _, future::BoxFuture};
use gpui::{App, AppContext as _, Entity, Global, SharedString, WeakEntity};

use super::{Conversation, End, Room};
use crate::{
    dictation::{Ear, Listening, Model, Tell, Trouble, dictation, words::in_language},
    i18n::language_code,
    main_window,
    preferences::preferences,
    store::{replacements, spoken_codes},
};

/// Quiet for this long after someone talked ends what they were saying.
const TURN_SILENCE: Duration = Duration::from_millis(1_200);

/// Reads aloud with the voices of the system, on this computer.
pub trait Speaker: Send + Sync {
    fn can_speak(&self) -> bool;
    /// Ends once it was read, or cut short.
    fn say(&self, text: String, language: String) -> BoxFuture<'static, Result<(), String>>;
    fn hush(&self);
}

pub struct ThisVoice;

impl Speaker for ThisVoice {
    fn can_speak(&self) -> bool {
        anlg_read_aloud::can_speak()
    }

    fn say(&self, text: String, language: String) -> BoxFuture<'static, Result<(), String>> {
        async move { anlg_read_aloud::speak(&text, &language).await }.boxed()
    }

    fn hush(&self) {
        anlg_read_aloud::stop();
    }
}

struct Installed {
    speaker: Arc<dyn Speaker>,
    now: Option<WeakEntity<Conversation>>,
}

impl Global for Installed {}

/// Without it nothing talks with the chat.
pub fn install(speaker: Arc<dyn Speaker>, cx: &mut App) {
    cx.set_global(Installed { speaker, now: None });
}

pub fn is_installed(cx: &App) -> bool {
    cx.has_global::<Installed>()
}

/// A conversation with the microphone and the voice of this computer. Nothing
/// when it has no voice.
pub fn enter(can_interrupt: bool, cx: &mut App) -> Option<Entity<Conversation>> {
    let speaker = cx.try_global::<Installed>()?.speaker.clone();
    if !speaker.can_speak() {
        return None;
    }
    let settings = preferences(cx).read(cx).settings();
    let ear = dictation(cx).read(cx).ear();
    ear.converse(true);
    let room = ThisRoom {
        ear,
        speaker,
        can_interrupt,
        main: settings.text("ai_language").to_string(),
        languages: spoken_codes(&settings),
        language: Mutex::default(),
        hushed: Arc::default(),
        replacements: replacements(&settings),
    };
    let talk = cx.new(|cx| Conversation::new(Arc::new(room), cx));
    cx.global_mut::<Installed>().now = Some(talk.downgrade());
    Some(talk)
}

/// Starts talking with the chat, opening it first, or ends it.
pub fn toggle(cx: &mut App) {
    let Some(installed) = cx.try_global::<Installed>() else {
        return;
    };
    let now = installed.now.as_ref().and_then(WeakEntity::upgrade);
    if let Some(talk) = now.filter(|talk| !talk.read(cx).is_over()) {
        talk.update(cx, |talk, cx| talk.end(End::Stopped, cx));
    } else {
        main_window::show(|shell, window, cx| shell.talk(window, cx), cx);
    }
}

struct ThisRoom {
    ear: Ear,
    speaker: Arc<dyn Speaker>,
    can_interrupt: bool,
    main: String,
    languages: Vec<String>,
    /// The whole answer is read in the language that it begins in.
    language: Mutex<Option<String>>,
    /// How many times it was cut short.
    hushed: Arc<AtomicU32>,
    replacements: Vec<Replacement>,
}

impl Room for ThisRoom {
    fn can_interrupt(&self) -> bool {
        self.can_interrupt
    }

    fn listen(
        &self,
        without_echo: bool,
        tell: Tell,
    ) -> BoxFuture<'static, Result<(), SharedString>> {
        let listening = Listening {
            turn: Some(VoiceTurn { without_echo }),
            silence: Some(TURN_SILENCE),
            ..Listening::default()
        };
        self.ear.listen(listening, tell)
    }

    fn cancel(&self) {
        self.ear.cancel();
    }

    fn transcribe(&self) -> BoxFuture<'static, Result<String, SharedString>> {
        let heard = self.ear.take(Model::Notes);
        let replacements = self.replacements.clone();
        async move {
            match heard.await {
                Ok(words) => Ok(apply_replacements(&words.text, &replacements)),
                Err(Trouble::NothingHeard) => Ok(String::new()),
                Err(trouble) => Err(trouble.text()),
            }
        }
        .boxed()
    }

    fn say(&self, sentence: String) -> BoxFuture<'static, Result<(), SharedString>> {
        let language = self
            .language
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(|| {
                dictation_language(&sentence, &self.languages).unwrap_or_else(|| self.main.clone())
            })
            .clone();
        let (speaker, hushed) = (self.speaker.clone(), self.hushed.clone());
        let at = hushed.load(Ordering::SeqCst);
        let saying = self.ear.runtime().spawn(async move {
            if hushed.load(Ordering::SeqCst) != at {
                return Ok(());
            }
            speaker
                .say(sentence, language_code(&language).to_owned())
                .await
        });
        async move {
            match saying.await {
                Ok(said) => said.map_err(|error| in_language(&error)),
                Err(error) => Err(in_language(&error.to_string())),
            }
        }
        .boxed()
    }

    fn hush(&self) {
        self.hushed.fetch_add(1, Ordering::SeqCst);
        self.speaker.hush();
    }

    fn asked(&self) {
        *self.language.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl Drop for ThisRoom {
    fn drop(&mut self) {
        self.ear.converse(false);
    }
}
