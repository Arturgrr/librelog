use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anlg_dictation_core::{
    context::ContextExclusions, modes::ModeRule, voice_command::VoiceCommand,
};
use anlg_dictation_engine::{
    insertion::{
        DictationInsertion, InsertMode, LiveTypingEnd,
        field::{DictationField, FieldRequest},
    },
    keyboard_layout::{KeyboardLayout, KeyboardLayoutSupport, KeyboardLayouts, Watch},
    return_to_app::ReturnTarget,
    target_app::TargetApp,
};
use anlg_dictation_sounds::{DictationCue, SoundSet};
use futures::{FutureExt as _, channel::mpsc::UnboundedSender, future::BoxFuture};

use super::{Desktop, Hold, Insertion, Keyboard, Message};

/// What a made up computer has and what was done to it.
#[derive(Default)]
pub struct Computer {
    pub app: Option<TargetApp>,
    pub mode: Option<String>,
    pub field: DictationField,
    /// Why nothing can be typed.
    pub refuses: Option<String>,
    pub no_field: bool,
    pub copied: Option<String>,
    pub typed: Vec<Insertion>,
    pub sounds: Vec<DictationCue>,
    pub undone: Vec<String>,
    /// What was typed while it was said.
    pub live: Vec<String>,
    pub ran: Vec<VoiceCommand>,
    pub sends_cancelled: usize,
    pub held: Vec<Hold>,
    pub layout: String,
    messages: Option<UnboundedSender<Message>>,
    tell_layout: Option<Box<dyn Fn(String) + Send>>,
}

/// A computer that touches nothing of the one it runs on.
#[derive(Clone, Default)]
pub struct FakeDesktop(Arc<Mutex<Computer>>);

impl FakeDesktop {
    pub fn computer(&self) -> MutexGuard<'_, Computer> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Its keyboard, for `dictation::install`.
    pub fn keyboard(&self, messages: UnboundedSender<Message>) -> Arc<dyn Keyboard> {
        self.computer().messages = Some(messages);
        Arc::new(self.clone())
    }

    pub fn press(&self, event: anlg_global_shortcuts::Event) {
        if let Some(messages) = &self.computer().messages {
            let _ = messages.unbounded_send(Message::Shortcut(event));
        }
    }

    /// The keys were given back, or taken again.
    pub fn let_go(&self, on: bool) {
        if let Some(messages) = &self.computer().messages {
            let _ = messages.unbounded_send(Message::LetGo(on));
        }
    }

    pub fn change_layout(&self, id: &str) {
        let mut computer = self.computer();
        computer.layout = id.into();
        if let Some(tell) = &computer.tell_layout {
            tell(id.into());
        }
    }

    fn now<T: Send + 'static>(
        &self,
        look: impl FnOnce(&mut Computer) -> T,
    ) -> BoxFuture<'static, T> {
        let found = look(&mut self.computer());
        async { found }.boxed()
    }
}

impl Keyboard for FakeDesktop {
    fn hold(&self, change: Hold) {
        self.computer().held.push(change);
    }

    fn let_go(&self) {}
}

impl Desktop for FakeDesktop {
    fn app_in_front(&self) -> BoxFuture<'static, Option<TargetApp>> {
        self.now(|it| it.app.clone())
    }

    fn place_in_front(&self) -> BoxFuture<'static, Option<ReturnTarget>> {
        self.now(|_| None)
    }

    fn mode(&self, rules: Vec<ModeRule>) -> BoxFuture<'static, Option<String>> {
        self.now(|it| {
            it.mode
                .clone()
                .filter(|mode| rules.iter().any(|rule| rule.id == *mode))
        })
    }

    fn read_field(&self, _: FieldRequest) -> BoxFuture<'static, DictationField> {
        self.now(|it| it.field.clone())
    }

    fn can_insert(&self) -> BoxFuture<'static, Result<(), String>> {
        self.now(|it| it.refuses.clone().map_or(Ok(()), Err))
    }

    fn insert(
        &self,
        insertion: Insertion,
    ) -> BoxFuture<'static, Result<DictationInsertion, String>> {
        self.now(|it| {
            let text = insertion.text.clone();
            if !it.no_field {
                it.typed.push(insertion);
            }
            Ok(DictationInsertion {
                text,
                no_field: it.no_field,
            })
        })
    }

    fn type_text(
        &self,
        text: String,
        return_to: Option<ReturnTarget>,
    ) -> BoxFuture<'static, Result<(), String>> {
        self.insert(Insertion {
            text,
            mode: InsertMode::Fit,
            exclusions: None,
            send: None,
            return_to,
        })
        .map(|done| done.map(|_| ()))
        .boxed()
    }

    fn undo(
        &self,
        typed: String,
        _: Option<ContextExclusions>,
    ) -> BoxFuture<'static, Result<(), String>> {
        self.now(|it| {
            it.undone.push(typed);
            Ok(())
        })
    }

    fn type_live(&self, _: String, sure: String, unsure: String) -> BoxFuture<'static, bool> {
        self.now(|it| {
            it.live.push(sure + &unsure);
            true
        })
    }

    fn finish_live(&self, _: String, text: Option<String>) -> BoxFuture<'static, LiveTypingEnd> {
        self.now(|it| {
            let placed = !it.live.is_empty() && text.is_some();
            it.live.extend(text.clone());
            LiveTypingEnd {
                placed,
                rest: text.filter(|_| !placed),
            }
        })
    }

    fn locked(&self) -> BoxFuture<'static, bool> {
        self.now(|_| false)
    }

    fn run(&self, command: VoiceCommand) -> BoxFuture<'static, Result<(), String>> {
        self.now(|it| {
            it.ran.push(command);
            Ok(())
        })
    }

    fn cancel_send(&self) {
        self.computer().sends_cancelled += 1;
    }

    fn copied_text(&self) -> BoxFuture<'static, Option<String>> {
        self.now(|it| it.copied.clone())
    }

    fn copy(&self, text: String) -> BoxFuture<'static, anyhow::Result<()>> {
        self.now(|it| {
            it.copied = Some(text);
            Ok(())
        })
    }

    fn play(&self, _: SoundSet, cue: DictationCue, _: f32) -> BoxFuture<'static, bool> {
        self.now(|it| {
            it.sounds.push(cue);
            true
        })
    }

    fn keyboard_layouts(&self) -> BoxFuture<'static, Result<KeyboardLayouts, String>> {
        self.now(|it| {
            Ok(KeyboardLayouts {
                support: KeyboardLayoutSupport::Supported,
                layouts: [("us", "English (US)"), ("br", "Portuguese (Brazil)")]
                    .map(|(id, name)| KeyboardLayout {
                        id: id.into(),
                        name: name.into(),
                    })
                    .into(),
                current: Some(it.layout.clone()),
            })
        })
    }

    fn watch_layout(&self, report: Box<dyn Fn(String) + Send>) -> Result<Watch, String> {
        let mut computer = self.computer();
        report(computer.layout.clone());
        computer.tell_layout = Some(report);
        let all = self.clone();
        Ok(Watch::new(move || {
            all.computer().tell_layout = None;
        }))
    }
}
