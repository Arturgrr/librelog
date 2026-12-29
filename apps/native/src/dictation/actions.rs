//! What the shortcuts of dictation do besides dictating.

use std::{
    sync::{Arc, PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

use anlg_dictation_core::{RefineReason, SpokenRules, voice_command::VoiceCommand};
use anlg_dictation_engine::{
    hud::HudEvent,
    insertion::{InsertMode, field::FieldRequest},
    keyboard_layout::KeyboardLayouts,
};
use anlg_global_shortcuts::Event as Shortcut;
use gpui::{Context, SharedString, Task};
use tokio_util::sync::CancellationToken;

use super::{
    Dictated, Dictation, Message, Trouble,
    desktop::Insertion,
    job::Desk,
    refine::{self, Moment},
    scripts, windows, words,
};
use crate::{
    hotkeys::RecordableKeys,
    i18n::{fill, tr},
    recorder::{Phase, recorder},
    store::{
        self, Destination, DictationChoices, DictationWriters, Keys, PROMPT_ACTION, Preset,
        Settings, VOICE_CHAT,
    },
    talk,
};

/// Past this, the person has moved on and would not expect it.
const UNDO_WITHIN: Duration = Duration::from_secs(5 * 60);

/// What a notice offers to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    Run(VoiceCommand),
    /// Dictates in another language from now on.
    Speak(String),
}

/// Which preset to switch to.
#[derive(Clone, Debug)]
pub enum To {
    Next,
    Place(usize),
    /// The one with this id, unless it is in use.
    Named(String),
}

/// What is kept from one dictation to the next.
#[derive(Default)]
pub(super) struct Last {
    /// What was typed, which can be undone.
    pub typed: Option<(String, Instant)>,
    pub heard: String,
    pub text: String,
    /// An action is under way, and another one has to wait.
    pub(super) busy: bool,
    /// The preset to use once the dictation or the meeting is over.
    waiting: Option<usize>,
}

impl Dictation {
    pub(super) fn act(&mut self, shortcut: Shortcut, cx: &mut Context<Self>) {
        match shortcut {
            Shortcut::PasteLast { pick: true } => self.pick(cx),
            Shortcut::PasteLast { pick: false } => self.paste(false, cx),
            Shortcut::SwitchPreset => {
                self.layouts.forget();
                self.switch_preset(To::Next, cx);
            }
            Shortcut::Action { id } => match &*id {
                "paste-raw" => self.paste(true, cx),
                "repeat" => self.repeat(cx),
                "undo" => self.undo(cx),
                "typed-text" => self.clean_typed(cx),
                "scratchpad" => cx.defer(windows::toggle_scratchpad),
                VOICE_CHAT => cx.defer(talk::toggle),
                id => {
                    if let Some(prompt) = id.strip_prefix(PROMPT_ACTION) {
                        self.switch_prompt(prompt, cx);
                    }
                }
            },
            _ => {}
        }
    }

    pub(super) fn is_dictating(&self) -> bool {
        self.status.capture.is_some() || !self.status.jobs.is_empty()
    }

    fn may_paste(&self, cx: &mut Context<Self>) -> bool {
        if self.is_dictating() {
            cx.emit(Dictated::Failed(tr(
                "Finish dictating before pasting your last dictation.",
            )));
        }
        !self.last.busy && !self.is_dictating()
    }

    /// Does `work`, and says what went wrong with it.
    fn alone<F>(&mut self, work: F)
    where
        F: Future<Output = Result<Option<HudEvent>, (Trouble, Option<HudEvent>)>> + Send + 'static,
    {
        self.last.busy = true;
        let desk = self.desk.clone();
        let work = self.runtime.spawn(work);
        self.runtime.spawn(async move {
            let shown = match work.await {
                Ok(Ok(shown)) => shown,
                Ok(Err((trouble, shown))) => {
                    desk.tell(Message::Failed(trouble.text()));
                    shown
                }
                Err(error) => {
                    tracing::error!(%error, "an action of dictation ended");
                    Some(HudEvent::Failed { reason: None })
                }
            };
            desk.tell(Message::Acted(shown));
        });
    }

    pub(super) fn acted(&mut self, shown: Option<HudEvent>, cx: &mut Context<Self>) {
        self.last.busy = false;
        // The indicator is the one of a dictation that began meanwhile.
        if let Some(event) = shown.filter(|_| !self.is_dictating()) {
            self.show(event, cx);
            self.shows = false;
        }
    }

    /// Pastes the last dictation again, or asks which one to paste, from a menu.
    pub fn paste_last(&mut self, pick: bool, cx: &mut Context<Self>) {
        // A pause gives the keys back too, and stops only the keys.
        let paused = cx
            .try_global::<RecordableKeys>()
            .is_some_and(|keys| keys.0.paused());
        if self.desk.keys_let_go.load(Ordering::Relaxed) && !paused {
            cx.emit(Dictated::Failed(if pick {
                tr("Finish recording the shortcut before pasting a dictation.")
            } else {
                tr("Finish recording the shortcut before pasting your last dictation.")
            }));
            return;
        }
        self.act(Shortcut::PasteLast { pick }, cx);
    }

    /// Switches to a preset that the person chose in a menu.
    pub fn choose_preset(&mut self, at: usize, cx: &mut Context<Self>) {
        self.layouts.forget();
        self.switch_preset(To::Place(at), cx);
    }

    /// The text that is selected in the app in front, when it may be read.
    pub fn selected_text(&self, cx: &Context<Self>) -> Task<Option<String>> {
        let desk = self.desk.clone();
        let exclusions = self.choices.as_ref().and_then(|it| it.exclusions.clone());
        let read = self.runtime.spawn(async move {
            let request = FieldRequest {
                operation_id: uuid::Uuid::new_v4().to_string(),
                context: false,
                selection: true,
                exclusions,
                selected_text: false,
                ocr: false,
                languages: Vec::new(),
            };
            desk.desktop.read_field(request).await.selection
        });
        cx.background_executor()
            .spawn(async move { read.await.ok().flatten() })
    }

    pub fn keyboard_layouts(&self, cx: &Context<Self>) -> Task<Result<KeyboardLayouts, String>> {
        let desk = self.desk.clone();
        let read = self
            .runtime
            .spawn(async move { desk.desktop.keyboard_layouts().await });
        cx.background_executor()
            .spawn(async move { read.await.map_err(|error| error.to_string()).flatten() })
    }

    fn paste(&mut self, as_heard: bool, cx: &mut Context<Self>) {
        if !self.may_paste(cx) {
            return;
        }
        let desk = self.desk.clone();
        let last = self.last_words(as_heard);
        self.alone(async move {
            let text = last.await;
            if text.is_empty() {
                desk.tell(Message::Say(tr("There's no dictation to paste yet.")));
                return Ok(None);
            }
            let typed = desk.desktop.type_text(text, None).await;
            typed.map_err(|error| (Trouble::from_engine(error), None))?;
            Ok(None)
        });
    }

    /// The last dictation, from the history or from before it was turned off.
    fn last_words(&self, as_heard: bool) -> impl Future<Output = String> + Send + use<> {
        let db = self.desk.db.clone();
        let (heard, text) = (self.last.heard.clone(), self.last.text.clone());
        async move {
            let kept = store::recent_dictations(&db, None, 1).await;
            let kept = kept.unwrap_or_else(|error| {
                tracing::warn!(%error, "the history could not be read");
                Vec::new()
            });
            let (kept_text, kept_heard) = kept
                .into_iter()
                .next()
                .map(|entry| (entry.text, entry.raw_text))
                .unwrap_or_default();
            let choices = if as_heard {
                [kept_heard, kept_text, heard]
            } else {
                [kept_text, text, String::new()]
            };
            let found = choices.into_iter().find(|text| !text.trim().is_empty());
            found.unwrap_or_default()
        }
    }

    /// The last dictation once more, with what is chosen now and in the app that
    /// is in front now.
    fn repeat(&mut self, cx: &mut Context<Self>) {
        let Some(choices) = self.choices.clone() else {
            return;
        };
        if !self.may_paste(cx) {
            return;
        }
        let desk = self.desk.clone();
        let last = self.last_words(true);
        self.alone(async move {
            let text = last.await;
            if text.is_empty() {
                desk.tell(Message::Say(tr("There's no dictation to repeat yet.")));
                return Ok(None);
            }
            desk.tell(Message::Show(choices.hud.clone()));
            desk.tell(Message::Show(HudEvent::Processing));
            match repeat(&desk, &choices, text).await {
                Ok(()) => Ok(Some(HudEvent::Completed)),
                Err(trouble) => Err((trouble, Some(HudEvent::Failed { reason: None }))),
            }
        });
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.last.busy {
            return;
        }
        if self.is_dictating() {
            cx.emit(Dictated::Failed(tr(
                "Finish dictating before undoing your last dictation.",
            )));
            return;
        }
        let typed = self.last.typed.take();
        let Some((typed, at)) = typed.filter(|(_, at)| at.elapsed() <= UNDO_WITHIN) else {
            cx.emit(Dictated::Say(tr("There's no dictation to undo.")));
            return;
        };
        let desk = self.desk.clone();
        let exclusions = self.choices.as_ref().and_then(|it| it.exclusions.clone());
        self.alone(async move {
            if let Err(error) = desk.desktop.undo(typed.clone(), exclusions).await {
                desk.tell(Message::Typed(Some((typed, at))));
                desk.tell(Message::Say(words::in_language(&error)));
            }
            Ok(None)
        });
    }

    /// Cleans up the text that is selected as it would a dictation.
    fn clean_typed(&mut self, cx: &mut Context<Self>) {
        let Some(choices) = self.choices.clone() else {
            return;
        };
        if self.last.busy {
            return;
        }
        if self.is_dictating() {
            cx.emit(Dictated::Failed(tr(
                "Finish dictating before cleaning up typed text.",
            )));
            return;
        }
        let desk = self.desk.clone();
        self.alone(async move {
            let failed = Some(HudEvent::Failed { reason: None });
            match clean_typed(&desk, &choices).await {
                Ok(shown) => Ok(shown),
                Err(Typed::Nothing(trouble)) => Err((trouble, None)),
                Err(Typed::Failed(trouble)) => Err((trouble, failed)),
            }
        });
    }

    /// Cleans up the words of an earlier dictation with what is chosen now, or
    /// rewrites them with a prompt. Also says why no model did, when none did.
    pub fn clean_again(
        &self,
        text: String,
        prompt: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(String, Option<SharedString>), SharedString>> {
        let Some(choices) = self.choices.clone() else {
            return Task::ready(Err(tr("There's nothing to clean up.")));
        };
        let (desk, keys) = (self.desk.clone(), self.keys_of_providers.clone());
        let work = self
            .runtime
            .spawn(async move { clean_again(&desk, &choices, &keys, text, prompt).await });
        cx.background_executor().spawn(async move {
            work.await
                .map_err(anyhow::Error::from)
                .map_err(Trouble::from)
                .flatten()
                .map_err(|trouble| match trouble {
                    Trouble::NothingHeard => tr("There's nothing to clean up."),
                    trouble => trouble.text(),
                })
        })
    }

    /// The next dictation says this term, for its sound to be known, or none does.
    pub fn teach(&mut self, term: Option<String>, cx: &mut Context<Self>) {
        *self
            .desk
            .teaching
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = term;
        cx.notify();
    }

    pub fn teaching(&self) -> Option<String> {
        self.desk
            .teaching
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Makes a prompt the one in use, or none when it was.
    fn switch_prompt(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(choices) = &self.choices else {
            return;
        };
        let Some(prompt) = choices.prompts.iter().find(|prompt| prompt.id == id) else {
            return;
        };
        let on = choices.prompt != id;
        let text = if on {
            tr("Cleanup prompt: {name}")
        } else {
            tr("Cleanup prompt {name} is off")
        };
        let text = fill(text, "name", &prompt.name());
        let value = if on { id.to_owned() } else { String::new() };
        self.save("dictation_cleanup_prompt", value);
        cx.emit(Dictated::Say(text.clone()));
        if self.status.capture.is_some() {
            self.notice(text, cx);
        }
    }

    fn save(&self, key: &'static str, value: String) {
        let desk = self.desk.clone();
        self.runtime.spawn(async move {
            if let Err(error) = store::set_setting(&desk.db, key, value.into()).await {
                tracing::error!(%error, "a setting of dictation was not saved");
                desk.tell(Message::Failed(tr(
                    "Could not save the changes. Try again.",
                )));
            }
        });
    }

    /// A new model in the middle of a dictation or a meeting would write it with
    /// another one than it began with, so the switch waits for it to end.
    pub fn switch_preset(&mut self, to: To, cx: &mut Context<Self>) {
        let after = if self.is_dictating() {
            Some(tr("Switching to {label} after this dictation."))
        } else if recorder(cx).read(cx).phase() != Phase::Idle {
            Some(tr("Switching to {label} after this meeting."))
        } else {
            None
        };
        let (desk, waiting) = (self.desk.clone(), self.last.waiting);
        self.runtime.spawn(async move {
            match switch(&desk, to, waiting, after.is_none()).await {
                Ok(Some((at, preset))) => {
                    let label = preset.label();
                    desk.tell(Message::Say(match &after {
                        Some(text) => fill(text.clone(), "label", &label),
                        None => label,
                    }));
                    desk.tell(Message::Waits(after.is_some().then_some(at)));
                }
                Ok(None) => {}
                Err(error) => desk.tell(Message::Failed(words::in_language(&error.to_string()))),
            }
        });
    }

    pub(super) fn waits(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        self.last.waiting = at;
        self.stop_waiting(cx);
    }

    /// Uses the preset that waited, when nothing keeps it from it any more.
    pub(super) fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        if self.is_dictating() || recorder(cx).read(cx).phase() != Phase::Idle {
            return;
        }
        if let Some(at) = self.last.waiting.take() {
            self.switch_preset(To::Place(at), cx);
        }
    }

    fn pick(&mut self, cx: &mut Context<Self>) {
        if self.last.busy || windows::is_picking(cx) {
            return;
        }
        if self.is_dictating() {
            cx.emit(Dictated::Failed(tr(
                "Finish dictating before pasting a dictation.",
            )));
            return;
        }
        let (db, desk) = (self.desk.db.clone(), self.desk.clone());
        let place = desk.desktop.place_in_front();
        let place = self.runtime.spawn(place);
        cx.spawn(async move |_, cx| {
            let place = place.await.ok().flatten();
            cx.update(|cx| windows::pick(db, place, cx));
        })
        .detach();
    }

    /// Types what was chosen in the picker, in the app that was in front.
    pub fn paste_picked(
        &mut self,
        text: String,
        into: Option<anlg_dictation_engine::return_to_app::ReturnTarget>,
    ) {
        let desk = self.desk.clone();
        self.alone(async move {
            // The window is gone before the text goes in.
            tokio::time::sleep(Duration::from_millis(100)).await;
            let typed = desk.desktop.type_text(text, into).await;
            typed.map_err(|error| (Trouble::from_engine(error), None))?;
            Ok(None)
        });
    }

    /// Does what a notice offered.
    pub fn accept(&mut self, deed: Deed) {
        match deed {
            Deed::Speak(language) => self.save("dictation_language", language),
            Deed::Run(command) => {
                let desk = self.desk.clone();
                self.runtime.spawn(run(desk, command));
            }
        }
    }

    /// Does not offer it again.
    pub fn refuse(&mut self, deed: &Deed) {
        let (Deed::Speak(language), Some(choices)) = (deed, &self.choices) else {
            return;
        };
        let mut told = choices.languages_told();
        told.push(language.clone());
        let told = serde_json::to_string(&told).unwrap_or_default();
        self.save("dictation_language_dismissed", told);
    }

    /// Scrolls or goes back at once. An app opens only once the person says so,
    /// for a name that was not heard well to open nothing.
    pub(super) fn command(&mut self, command: VoiceCommand, cx: &mut Context<Self>) {
        if let VoiceCommand::Open { app } = &command {
            let text = fill(tr("Open {app}?"), "app", app);
            windows::offer(text, None, tr("Open"), Deed::Run(command.clone()), cx);
        } else {
            self.accept(Deed::Run(command));
        }
    }

    /// Offers the language that the last dictation was in, once until the app
    /// starts again.
    pub(super) fn offer_language(&mut self, language: String, cx: &mut Context<Self>) {
        let code = crate::i18n::language_code(&language).to_owned();
        if !self.offered.insert(code) {
            return;
        }
        let name = crate::i18n::language_name(&language);
        windows::offer(
            tr("Speaking another language?"),
            Some(fill(
                tr("Your last dictation sounded like {name}."),
                "name",
                &name,
            )),
            fill(tr("Dictate in {name}"), "name", &name),
            Deed::Speak(language),
            cx,
        );
    }
}

async fn run(desk: Arc<Desk>, command: VoiceCommand) {
    if let Err(error) = desk.desktop.run(command).await {
        desk.tell(Message::Failed(words::in_language(&error)));
    }
}

/// Why the selected text stays as it is.
enum Typed {
    /// Before anything was done.
    Nothing(Trouble),
    Failed(Trouble),
}

async fn clean_typed(desk: &Desk, choices: &DictationChoices) -> Result<Option<HudEvent>, Typed> {
    let mut refining = choices.refining.clone();
    let field = desk
        .desktop
        .read_field(FieldRequest {
            operation_id: uuid::Uuid::new_v4().to_string(),
            context: refining.context,
            selection: true,
            exclusions: choices.exclusions.clone(),
            selected_text: false,
            ocr: false,
            languages: Vec::new(),
        })
        .await;
    let selected = field.selection.clone().zip(field.fingerprint.clone());
    let Some((selection, fingerprint)) = selected.filter(|(text, _)| !text.is_empty()) else {
        return Err(Typed::Nothing(Trouble::Said(tr(
            "Select the text to clean up first. Text in password fields and apps dictation never reads can't be cleaned up.",
        ))));
    };
    desk.tell(Message::Show(choices.hud.clone()));
    desk.tell(Message::Show(HudEvent::Processing));
    // It was written, so what is only said means nothing in it.
    refining.spoken = SpokenRules {
        languages: refining.spoken.languages,
        ..Default::default()
    };
    refining.cleanup = true;
    refining.voice_edit = false;
    refining.rewrites = false;
    refining.neutral = false;
    refining.skip_below = 0;
    refining.assistant_name.clear();
    let refined = refine::refine(
        &desk.here,
        &choices.writers,
        refining,
        Moment {
            operation: uuid::Uuid::new_v4().to_string(),
            text: selection.trim().to_owned(),
            terms: anlg_dictation_core::rank_terms(&choices.terms),
            field: Some(&field),
            extra: None,
            prompt: None,
            before: None,
        },
        &CancellationToken::new(),
    )
    .await
    .map_err(Typed::Failed)?;
    match refined.raw {
        None => {}
        Some(RefineReason::NoModel) => desk.tell(Message::Say(tr(
            "No AI model is available for cleanup, so only your Dictionary and style were applied.",
        ))),
        Some(_) => desk.tell(Message::Say(tr(
            "Your AI model couldn't clean up the selected text, so only your Dictionary and style were applied.",
        ))),
    }
    let Some(text) = replacement(&selection, &refined.text) else {
        if refined.raw.is_none() {
            desk.tell(Message::Say(tr("The selected text needs no changes.")));
        }
        return Ok(Some(HudEvent::Cancelled));
    };
    if choices.destination == Destination::Clipboard {
        let copied = desk.desktop.copy(text).await;
        copied.map_err(|error| Typed::Failed(error.into()))?;
        return Ok(Some(HudEvent::Copied {
            label: tr("Copied").into(),
        }));
    }
    desk.desktop
        .insert(Insertion {
            text,
            mode: InsertMode::ReplaceSelection { fingerprint },
            exclusions: choices.exclusions.clone(),
            send: None,
            return_to: None,
        })
        .await
        .map_err(|error| Typed::Failed(Trouble::from_engine(error)))?;
    Ok(Some(HudEvent::Completed))
}

/// The text with the spaces that were around the selection, unless nothing
/// changes.
fn replacement(selection: &str, text: &str) -> Option<String> {
    let text = text.trim();
    let start = &selection[..selection.len() - selection.trim_start().len()];
    let end = &selection[selection.trim_end().len()..];
    let replaced = format!("{start}{text}{end}");
    (!text.is_empty() && replaced != selection).then_some(replaced)
}

async fn clean_again(
    desk: &Desk,
    choices: &DictationChoices,
    keys: &Keys,
    text: String,
    prompt: Option<String>,
) -> Result<(String, Option<SharedString>), Trouble> {
    // They are not looked for while dictation is off.
    let writers = DictationWriters::load(&desk.db, keys).await?;
    let mut refining = choices.refining.clone();
    refining.cleanup = true;
    refining.voice_edit = false;
    refining.context = false;
    let deadline = refining.deadline.as_secs().to_string();
    let refined = refine::refine(
        &desk.here,
        &writers,
        refining,
        Moment {
            operation: uuid::Uuid::new_v4().to_string(),
            text,
            terms: anlg_dictation_core::rank_terms(&choices.terms),
            field: None,
            extra: None,
            prompt,
            before: None,
        },
        &CancellationToken::new(),
    )
    .await?;
    let why = match refined.raw {
        None | Some(RefineReason::TooShort) => refined.notice,
        Some(RefineReason::TimedOut) => Some(fill(
            tr("Your model didn't answer within {seconds} seconds, so this is the text as heard."),
            "seconds",
            &deadline,
        )),
        Some(RefineReason::NoModel) => Some(tr(
            "No AI model is available, so this is the text as heard.",
        )),
        Some(_) => Some(tr(
            "Your model couldn't clean this up, so this is the text as heard.",
        )),
    };
    Ok((refined.text, why))
}

async fn repeat(desk: &Desk, choices: &DictationChoices, text: String) -> Result<(), Trouble> {
    let app = desk.desktop.app_in_front().await;
    let rules = choices.rules_of_modes();
    let mode = if rules.is_empty() {
        None
    } else {
        desk.desktop.mode(rules).await
    };
    let mode = choices
        .modes
        .iter()
        .find(|it| Some(&it.id) == mode.as_ref());
    let mut refining = choices.refining_in(mode, app.as_ref());
    refining.voice_edit = false;
    refining.context = false;
    let refined = refine::refine(
        &desk.here,
        &choices.writers,
        refining,
        Moment {
            operation: uuid::Uuid::new_v4().to_string(),
            text,
            terms: anlg_dictation_core::rank_terms(&choices.terms),
            field: None,
            extra: None,
            prompt: choices.prompt_in(mode),
            before: None,
        },
        &CancellationToken::new(),
    )
    .await?;
    if let Some(notice) = refined.notice {
        desk.tell(Message::Say(notice));
    }
    let text = scripts::run(desk, choices, refined.text, app).await;
    let inserted = desk
        .desktop
        .insert(Insertion {
            text,
            mode: InsertMode::Fit,
            exclusions: choices.exclusions.clone(),
            send: None,
            return_to: None,
        })
        .await
        .map_err(Trouble::from_engine)?;
    if inserted.no_field {
        desk.desktop.copy(inserted.text).await?;
        desk.tell(Message::Say(tr(
            "No text field, so it was copied to the clipboard",
        )));
    } else {
        desk.tell(Message::Typed(Some((inserted.text, Instant::now()))));
    }
    Ok(())
}

/// Finds the preset, and uses it when it is time.
async fn switch(
    desk: &Desk,
    to: To,
    waiting: Option<usize>,
    now: bool,
) -> anyhow::Result<Option<(usize, Preset)>> {
    let settings = Settings::load(&desk.db).await?;
    let presets = store::presets(&settings);
    if presets.len() < 2 {
        return Ok(None);
    }
    let from = waiting.or_else(|| store::preset_in_use(&settings, &presets));
    let at = match to {
        To::Place(at) => at,
        To::Next => from.map_or(0, |at| (at + 1) % presets.len()),
        To::Named(id) => match presets.iter().position(|preset| preset.id == id) {
            Some(at) if Some(at) != from => at,
            _ => return Ok(None),
        },
    };
    let Some(preset) = presets.get(at).cloned() else {
        return Ok(None);
    };
    if now {
        store::use_preset(&desk.db, &preset).await?;
    }
    Ok(Some((at, preset)))
}
