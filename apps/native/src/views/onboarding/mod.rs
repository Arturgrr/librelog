//! The first setup, which can be gone through again from the settings.

mod practice;
mod status;
#[cfg(test)]
mod tests;

pub(super) use self::status::{Chosen, State, chosen};

use std::{rc::Rc, sync::mpsc};

use anlg_dictation_sounds::speaker::{SoundControl, to_speaker};
use gpui::{
    AnyElement, App, Context, Div, Entity, EventEmitter, Global, Render, ScrollHandle,
    SharedString, Stateful, Window, div, img, prelude::*, px,
};
use serde::{Deserialize, Serialize};

use self::{
    practice::Practice,
    status::{Install, InstallState, install, offered},
};
use super::{
    overlays::{Anchor, Overlays},
    permission_blocks as allow,
    picker::{Choice, Mark, Picker},
    settings::{
        SettingsView,
        ai::{IntelligencePage, TranscriptionPage, kit},
        choose_main_language, setup,
    },
};
use crate::{
    annotate,
    backup::backups,
    capture, flags,
    i18n::{fill, language_code, language_name, own_language_name, tr},
    models::{For, Model, models},
    permissions::{Permission, asks_for_screen, permissions},
    preferences::preferences,
    providers::{Kind, providers},
    store::{self, Store, WelcomeNote},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, icon_button, raise, text_button},
        theme::{MEDIUM, radius, theme},
    },
};

const WIDTH: f32 = 576.;
const REPOSITORY: &str = "https://github.com/Arturgrr/librelog";
const VOLUME: f32 = 0.2;

/// Plays the music of the setup, until what it gives is dropped.
#[derive(Clone, Copy)]
pub struct Music(pub fn() -> mpsc::Sender<SoundControl>);

impl Global for Music {}

impl Music {
    pub fn on_the_computer() -> Self {
        Self(|| {
            let music = include_bytes!("../../../../../plugins/sfx/sounds/bgm.mp3").as_slice();
            to_speaker(music, true, VOLUME, std::time::Duration::ZERO, None).0
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    Permissions,
    Transcription,
    Intelligence,
    Meetings,
    Dictation,
    Capture,
    Annotate,
    Final,
}

fn steps() -> Vec<Step> {
    use Step::*;

    let has = |step: &Step| match step {
        Permissions => cfg!(target_os = "macos"),
        Capture => capture::available(),
        Annotate => annotate::available(),
        _ => true,
    };
    [
        Permissions,
        Transcription,
        Intelligence,
        Meetings,
        Dictation,
        Capture,
        Annotate,
        Final,
    ]
    .into_iter()
    .filter(has)
    .collect()
}

/// Where a setup that was not finished goes on.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
struct Saved {
    step: Option<Step>,
    /// They went on without a model that transcribes.
    without_speech: bool,
}

const SAVED: &str = "NativeSetup";

/// Whether the setup was never finished in this profile. Who already has notes
/// is not asked to.
pub fn is_needed(cx: &App) -> bool {
    let store = cx.global::<Store>();
    if let Some(needed) = flags::get(store.profile(), flags::SETUP_NEEDED) {
        return needed;
    }
    !store
        .block_on(|db| async move { store::has_notes(&db).await })
        .unwrap_or(false)
}

pub enum SetupEvent {
    /// With the note that welcomes the first time.
    Done(Option<String>),
    /// Left before the end, which only who did it before can.
    Left,
}

#[derive(Clone, Copy, PartialEq)]
enum Finish {
    Waiting,
    Working,
    Failed,
}

pub struct Onboarding {
    again: bool,
    saved: Saved,
    /// The one they got to.
    step: Step,
    /// A step before it whose choice is gone, shown until it is made.
    missing: Option<Step>,
    music: Option<mpsc::Sender<SoundControl>>,
    muted: bool,
    overlays: Entity<Overlays>,
    speech: Entity<TranscriptionPage>,
    text: Entity<IntelligencePage>,
    rows: Option<(Step, Entity<SettingsView>)>,
    practice: Entity<Practice>,
    language: Anchor,
    scroll: ScrollHandle,
    finish: Finish,
    /// Made before the setup could be said to be done.
    welcome: Option<String>,
    _shown: Rc<()>,
}

impl EventEmitter<SetupEvent> for Onboarding {}

impl Drop for Onboarding {
    fn drop(&mut self) {
        if let Some(music) = &self.music {
            let _ = music.send(SoundControl::Stop);
        }
    }
}

impl Onboarding {
    pub fn new(again: bool, cx: &mut Context<Self>) -> Self {
        let saved = if again {
            Saved::default()
        } else {
            let profile = cx.global::<Store>().profile();
            flags::get(profile, SAVED).unwrap_or_default()
        };
        let steps = steps();
        let step = saved
            .step
            .filter(|step| steps.contains(step))
            .unwrap_or(steps[0]);
        let permissions = permissions(cx);
        let mut needed = vec![Permission::Microphone];
        if cfg!(target_os = "macos") {
            needed.extend([Permission::SystemAudio, Permission::Accessibility]);
        }
        let shown = permissions.update(cx, |it, cx| it.show(&needed, asks_for_screen(), cx));
        cx.observe(&permissions, |this: &mut Self, permissions, cx| {
            let permissions = permissions.read(cx);
            if this.current() == Step::Permissions
                && [
                    Permission::Microphone,
                    Permission::SystemAudio,
                    Permission::Accessibility,
                ]
                .into_iter()
                .all(|it| permissions.get(it).is_given())
            {
                this.go_on(cx);
            }
            cx.notify();
        })
        .detach();
        cx.on_release(|_, cx| permissions_closed(cx)).detach();
        cx.observe(&preferences(cx), |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models(cx), |_, _, cx| cx.notify()).detach();
        let backups = backups(cx);
        cx.observe(&backups, |_, _, cx| cx.notify()).detach();
        let providers = providers(cx);
        cx.observe(&providers, |_, _, cx| cx.notify()).detach();
        Self {
            again,
            saved,
            step,
            missing: None,
            music: cx.try_global::<Music>().map(|music| (music.0)()),
            muted: false,
            overlays: cx.new(|_| Overlays::default()),
            speech: cx.new(|cx| TranscriptionPage::new(cx).embedded()),
            text: cx.new(|cx| IntelligencePage::new(cx).embedded()),
            rows: None,
            practice: cx.new(Practice::new),
            language: Anchor::default(),
            scroll: ScrollHandle::new(),
            finish: Finish::Waiting,
            welcome: None,
            _shown: shown,
        }
    }

    fn go_to(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        self.saved.step = Some(step);
        self.remember(cx);
        self.show_step();
        cx.notify();
    }

    fn show_step(&self) {
        let at = steps()
            .iter()
            .filter(|step| **step < self.current())
            .count();
        self.scroll.scroll_to_top_of_item(at);
    }

    fn remember(&self, cx: &App) {
        if self.again {
            return;
        }
        let profile = cx.global::<Store>().profile();
        if let Err(error) = flags::set(profile, SAVED, self.saved) {
            tracing::warn!(%error, "could not keep the step of the setup");
        }
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = steps().into_iter().find(|step| *step > self.current()) {
            self.go_to(next, cx);
        }
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(last) = steps()
            .into_iter()
            .rev()
            .find(|step| *step < self.current())
        {
            self.go_to(last, cx);
        }
    }

    fn current(&self) -> Step {
        self.missing
            .map_or(self.step, |missing| self.step.min(missing))
    }

    fn look_for_missing(&mut self, speech: bool, text: bool, cx: &mut App) {
        let providers = providers(cx);
        let known = providers.read(cx).loaded(cx) && models(cx).read(cx).loaded();
        self.missing = if !known {
            None
        } else if !speech && !self.saved.without_speech {
            Some(Step::Transcription)
        } else {
            (!text).then_some(Step::Intelligence)
        };
    }

    fn mute(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        if let Some(music) = &self.music {
            let volume = if self.muted { 0. } else { VOLUME };
            let _ = music.send(SoundControl::SetVolume(volume));
        }
        cx.notify();
    }

    fn done(&mut self, cx: &mut Context<Self>) {
        if self.again {
            cx.emit(SetupEvent::Done(None));
            return;
        }
        if self.finish == Finish::Working {
            return;
        }
        self.finish = Finish::Working;
        cx.notify();
        let made = self.welcome.clone();
        let profile = cx.global::<Store>().profile().to_owned();
        let note = WelcomeNote {
            title: tr("Welcome to Librelog").into(),
            about: tr("A quick introduction to Librelog.").into(),
            text: tr("Welcome to Librelog 👋\n\n\nThis note is a quick way to see how Librelog works.\n\n\nClick **Record** in the top-right corner and talk for a minute, or play a video with someone speaking. Librelog saves the audio on your device. To create a transcript and notes, choose a provider in **Settings → Transcription**; if one is not ready, Librelog will show you a setup shortcut.\n\n\nWhen you stop recording, Librelog will create your summary automatically if transcription and intelligence are configured.").into(),
        };
        let work = cx.global::<Store>().spawn(move |db| async move {
            let id = match made {
                Some(id) => id,
                None => store::welcome_note(&db, note).await?,
            };
            anyhow::Ok(id)
        });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| {
                let done = made.map_err(anyhow::Error::from).flatten().and_then(|id| {
                    this.welcome = Some(id.clone());
                    flags::set(&profile, flags::SETUP_NEEDED, false)?;
                    flags::set(&profile, SAVED, Saved::default())?;
                    Ok(id)
                });
                match done {
                    Ok(id) => cx.emit(SetupEvent::Done(Some(id))),
                    Err(error) => {
                        tracing::error!(%error, "could not end the setup");
                        this.finish = Finish::Failed;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn choose_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = |cx: &App| {
            let settings = preferences(cx).read(cx).settings();
            language_code(&settings.text("ai_language")).to_owned()
        };
        let choices = move |query: &str, cx: &App| {
            let current = chosen(cx);
            let mut all: Vec<_> = super::settings::languages()
                .into_iter()
                .map(|(code, _)| {
                    let own = own_language_name(&code);
                    let here = language_name(&code);
                    let label = if own.to_lowercase() == here.to_lowercase() {
                        own
                    } else {
                        format!("{own} · {here}")
                    };
                    Choice {
                        mark: if code == current {
                            Mark::Chosen
                        } else {
                            Mark::None
                        },
                        label: label.into(),
                        key: code,
                        ..Choice::default()
                    }
                })
                .filter(|it| kit::matches(query, &[&it.label]))
                .collect();
            all.sort_by_key(|it| it.label.to_lowercase());
            all
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search language..."),
                tr("No matching languages found"),
                choices,
                |code, _, cx| choose_main_language(code, cx),
                cx,
            )
        });
        let at = self.language.below();
        self.overlays
            .update(cx, |overlays, cx| overlays.open_at(at, picker, window, cx));
    }

    fn render_top(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let settings = preferences(cx).read(cx).settings();
        let code = settings.text("ai_language");
        let name = own_language_name(if code.is_empty() {
            "en"
        } else {
            language_code(&code)
        });
        let language = div()
            .id("setup-language")
            .debug_selector(|| "setup-language".into())
            .a11y_button(fill(tr("Language: {languageName}"), "languageName", &name))
            .relative()
            .h_7()
            .px(px(6.))
            .flex()
            .items_center()
            .gap_1()
            .rounded(radius::MD)
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .child(self.language.track())
            .child(icon("GlobeIcon", px(16.), colors.icon_muted))
            .child(name)
            .child(icon("ArrowDown01Icon", px(12.), colors.icon_muted))
            .on_click(cx.listener(|this, _, window, cx| this.choose_language(window, cx)));
        let (sound, mute) = if self.muted {
            ("VolumeXIcon", tr("Unmute"))
        } else {
            ("VolumeHighIcon", tr("Mute"))
        };
        div()
            .h_12()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .pr_3()
            .child(language)
            .children(self.music.is_some().then(|| {
                icon_button("setup-mute", mute, sound, window)
                    .on_click(cx.listener(|this, _, _, cx| this.mute(cx)))
            }))
            .children(self.again.then(|| {
                icon_button("setup-leave", tr("Leave the setup"), "XIcon", window)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SetupEvent::Left)))
            }))
    }

    /// The step that is open whole, and the ones before it as one line.
    fn section(
        &self,
        step: Step,
        words: Words,
        body: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let Some(body) = body else {
            let change = (step != Step::Permissions).then(|| {
                div()
                    .id(SharedString::from(format!("setup-change-{step:?}")))
                    .debug_selector(|| format!("setup-change-{step:?}"))
                    .a11y_button(tr("Change"))
                    .cursor_pointer()
                    .hover(|view| view.text_color(colors.text_base).underline())
                    .child(tr("Change"))
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(step, cx)))
            });
            return div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(TEXT_XS)
                .line_height(px(16.))
                .text_color(colors.text_muted)
                .child(icon("CheckIcon", px(16.), colors.text_base))
                .child(words.done)
                .children(change)
                .into_any_element();
        };
        let skip = words.optional.then(|| {
            div()
                .id("setup-skip")
                .debug_selector(|| "setup-skip".into())
                .a11y_button(tr("Skip"))
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(14.))
                .text_color(colors.text_muted)
                .cursor_pointer()
                .hover(|view| view.text_color(colors.text_base))
                .child(tr("Skip"))
                .child(icon("ArrowRight01Icon", px(12.), colors.icon_muted))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.current() == Step::Capture {
                        preferences(cx).update(cx, |it, cx| {
                            it.set([("capture_enabled", false.into())], cx);
                        });
                    }
                    this.go_on(cx);
                }))
        });
        div()
            .pt_4()
            .flex()
            .flex_col()
            .children(words.eyebrow.map(|text| {
                div()
                    .mb(px(2.))
                    .text_size(px(11.))
                    .font_weight(MEDIUM)
                    .text_color(colors.text_faint)
                    .child(text.to_uppercase())
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("setup-title")
                            .a11y_heading(words.title.clone(), 2)
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(words.title),
                    )
                    .children(skip),
            )
            .children(words.about.map(|text| {
                div()
                    .mt_3()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(colors.text_muted)
                    .child(text)
            }))
            .child(div().pt_6().child(body))
            .into_any_element()
    }

    fn permissions(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(allow::microphone(
                tr("Help Librelog listen to you"),
                window,
                cx,
            ))
            .child(allow::system_audio(window, cx))
            .child(allow::accessibility(
                tr("Librelog can read the meeting and type for you"),
                tr("Help Librelog read the meeting and type for you"),
                window,
                cx,
            ))
            .into_any_element()
    }

    fn models(
        &self,
        picker: AnyElement,
        above: Option<AnyElement>,
        says: Vec<AnyElement>,
        buttons: Vec<AnyElement>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(above)
            .child(picker)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .gap_y_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .children(says),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .children(buttons),
                    ),
            )
            .into_any_element()
    }

    fn transcription(
        &self,
        speech: Option<&Chosen>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can = speech.is_some_and(Chosen::may_go_on);
        let mut says = vec![chosen_model_line(speech, window)];
        let mut buttons = Vec::new();
        if !can {
            says.push(
                kit::small(tr("You can also go on without one. Meetings and dictation ask you to choose a model when you first use them."), window)
                    .into_any_element(),
            );
            buttons.push(
                quiet("setup-without", tr("Continue without a model"), window)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.saved.without_speech = true;
                        this.go_on(cx);
                    }))
                    .into_any_element(),
            );
        }
        let next = go(
            "setup-continue",
            tr("Continue to Intelligence"),
            can,
            window,
        )
        .when(can, |view| {
            view.on_click(cx.listener(|this, _, _, cx| {
                this.saved.without_speech = false;
                this.go_on(cx);
            }))
        });
        buttons.push(next.into_any_element());
        let picker = self.speech.clone().into_any_element();
        self.models(picker, None, says, buttons)
    }

    fn intelligence(
        &self,
        speech: Option<&Chosen>,
        text: Option<&Chosen>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let settled = self.saved.without_speech || speech.is_some_and(Chosen::may_go_on);
        let can = settled && text.is_some_and(Chosen::may_go_on);
        let mut says = vec![chosen_model_line(text, window)];
        if !settled {
            let (why, color) = match speech {
                None => (tr("Transcription isn’t set up yet."), colors.text_muted),
                Some(speech) => (
                    fill(tr("Transcription isn’t ready: {0}"), "0", &speech.says()),
                    colors.danger,
                ),
            };
            says.push(div().text_color(color).child(why).into_any_element());
        }
        let back = quiet("setup-back", tr("Back"), window)
            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)));
        let next = go("setup-continue", tr("Continue"), can, window).when(can, |view| {
            view.on_click(cx.listener(|this, _, _, cx| this.go_on(cx)))
        });
        let offer = if text.is_none() {
            offer(window, cx)
        } else {
            None
        };
        let buttons = vec![back.into_any_element(), next.into_any_element()];
        self.models(self.text.clone().into_any_element(), offer, says, buttons)
    }

    /// The rows of an optional step, and the button that goes on.
    fn rows(
        &mut self,
        step: Step,
        speech: Option<&Chosen>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.rows.as_ref().is_none_or(|(of, _)| *of != step) {
            let make = match step {
                Step::Dictation => setup::dictation,
                Step::Capture => setup::capture,
                Step::Annotate => setup::annotate,
                _ => setup::meetings,
            };
            let overlays = self.overlays.clone();
            let view = cx.new(|cx| SettingsView::alone(make, overlays, cx));
            self.rows = Some((step, view));
        }
        let view = self.rows.as_ref().map(|(_, view)| view.clone());
        let settings = preferences(cx).read(cx).settings();
        let practice = (step == Step::Dictation && settings.is_on("dictation_enabled"))
            .then(|| self.practice(speech, window, cx));
        div()
            .max_w(px(WIDTH))
            .flex()
            .flex_col()
            .gap_5()
            .children(view)
            .children(practice)
            .child(
                go("setup-continue", tr("Continue"), true, window)
                    .on_click(cx.listener(|this, _, _, cx| this.go_on(cx))),
            )
            .into_any_element()
    }

    fn practice(
        &self,
        speech: Option<&Chosen>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let notice = raise(div(), window)
            .id("practice-model")
            .role(gpui::Role::Status)
            .p_3()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .rounded(radius::LG)
            .bg(colors.surface_raised_base)
            .text_size(px(14.))
            .line_height(px(20.));
        match speech.map(|speech| (speech, &speech.state)) {
            Some((_, status::State::Ready)) => self.practice.clone().into_any_element(),
            None => notice
                .child(tr("Dictation needs a transcription model, and none is set up yet. You can choose one now, or continue and set it up later."))
                .child(
                    text_button("practice-choose", tr("Choose a model"), window)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.go_to(Step::Transcription, cx);
                        })),
                )
                .into_any_element(),
            Some((speech, status::State::Installing(done))) => notice
                .child(fill(
                    tr("{name} is still downloading. You can try dictation once it finishes, or continue now; it keeps downloading in the background."),
                    "name",
                    &speech.name(),
                ))
                .child(bar("practice-download", speech.name().into(), *done, window))
                .into_any_element(),
            Some((speech, state)) => notice
                .when(matches!(state, status::State::Broken(_)), |view| {
                    view.text_color(colors.danger)
                })
                .child(speech.says())
                .into_any_element(),
        }
    }

    fn last(
        &self,
        install: Option<Install>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let waits = install.is_some();
        let working = self.finish == Finish::Working;
        let label = if self.again {
            tr("Back to Librelog")
        } else {
            tr("Open Librelog")
        };
        let can = self.again || !(waits || working);
        let open = go("setup-finish", label, can, window).when(can, |view| {
            view.on_click(cx.listener(|this, _, _, cx| this.done(cx)))
        });
        let failed = (self.finish == Finish::Failed).then(|| {
            let text = tr("Couldn't open Librelog. Please try again.");
            div()
                .id("setup-failed")
                .a11y_status(text.clone(), true)
                .text_color(colors.danger)
                .child(text)
        });
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_5()
            .text_size(px(14.))
            .line_height(px(20.))
            .children(install.map(|install| self.install(install, window, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(open)
                    .when(waits && !self.again, |view| {
                        view.child(kit::small(
                            tr("Opens when the models finish installing"),
                            window,
                        ))
                    })
                    .children(failed),
            )
            .into_any_element()
    }

    fn install(&self, install: Install, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let done = install.state.done();
        let failed = matches!(install.state, InstallState::Failed(_));
        let mut figures = Vec::new();
        if done > 0 {
            figures.push(format!("{done}%"));
        }
        if let Some(size) = install.size {
            let whole = kit::size(size);
            figures.push(if done > 0 {
                format!("{} / {whole}", kit::size(size * u64::from(done) / 100))
            } else {
                whole
            });
        }
        let stopped = match &install.state {
            InstallState::Failed(why) => Some((why.clone(), tr("Try again"))),
            InstallState::Stopped => Some((
                tr("The download stopped before it finished."),
                tr("Resume download"),
            )),
            _ => None,
        };
        let model = install.model.clone();
        let stopped = stopped.map(|(why, label)| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    kit::small(why, window)
                        .flex_1()
                        .min_w_0()
                        .when(failed, |view| view.text_color(colors.danger)),
                )
                .child(
                    text_button("setup-download", label, window).on_click(move |_, _, cx| {
                        let model = model.clone();
                        models(cx).update(cx, |it, cx| it.download(model, For::Notes, cx));
                    }),
                )
        });
        raise(div(), window)
            .id("setup-install")
            .a11y_group(gpui::Role::Group, tr("Model installation"))
            .w_full()
            .max_w(px(512.))
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .rounded(radius::XL)
            .bg(colors.surface_raised_base)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x_2()
                    .child(div().font_weight(MEDIUM).child(install.name.clone()))
                    .child(kit::faint(install.provider, window))
                    .child(div().flex_1())
                    .child(
                        kit::small(install.state.says(), window)
                            .when(failed, |view| view.text_color(colors.danger)),
                    ),
            )
            .child(bar("setup-progress", install.name, done, window))
            .children(
                (!figures.is_empty()).then(|| kit::figures(figures.join(" · ").into(), window)),
            )
            .children(stopped)
            .child(
                div()
                    .id("setup-change-model")
                    .a11y_button(tr("Change model"))
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .cursor_pointer()
                    .hover(|view| view.text_color(colors.text_base).underline())
                    .child(tr("Change model"))
                    .on_click(cx.listener(|this, _, _, cx| this.go_to(Step::Transcription, cx))),
            )
            .into_any_element()
    }
}

fn permissions_closed(cx: &mut App) {
    permissions(cx).read(cx).close_help();
}

struct Words {
    eyebrow: Option<SharedString>,
    title: SharedString,
    done: SharedString,
    about: Option<SharedString>,
    optional: bool,
}

fn words(step: Step, speech: Option<&Chosen>, text: Option<&Chosen>, installing: bool) -> Words {
    let summary = |of: SharedString, chosen: Option<&Chosen>| {
        let says = match chosen {
            None => tr("not set up").to_string(),
            Some(it) if it.state == status::State::Ready => it.name(),
            Some(it) => format!("{} · {}", it.name(), it.says()),
        };
        SharedString::from(format!("{of}: {says}"))
    };
    let optional = |title: SharedString, done: SharedString, about: SharedString| Words {
        eyebrow: Some(tr("Optional")),
        title,
        done,
        about: Some(about),
        optional: true,
    };
    match step {
        Step::Permissions => Words {
            eyebrow: None,
            title: tr("Start with permissions"),
            done: tr("Permissions granted"),
            about: Some(tr(
                "Librelog needs microphone and system audio to transcribe your meetings, plus Accessibility to read meeting controls and to type what you dictate.",
            )),
            optional: false,
        },
        Step::Transcription => Words {
            eyebrow: Some(tr("1 of 2 · Transcription")),
            title: tr("How your meetings become text"),
            done: summary(tr("Transcription"), speech),
            about: Some(tr(
                "Install a model on this computer or connect a cloud provider. It works for notes, dictation and Show; each can have its own later.",
            )),
            optional: false,
        },
        Step::Intelligence => Words {
            eyebrow: Some(tr("2 of 2 · Intelligence")),
            title: tr("Who writes your summaries"),
            done: summary(tr("Intelligence"), text),
            about: Some(tr(
                "Run a model on this computer or use an API key. It’s the same list as Settings › Intelligence.",
            )),
            optional: false,
        },
        Step::Meetings => optional(
            tr("Your meetings"),
            tr("Meetings"),
            tr("What Librelog does when a meeting starts and when it ends."),
        ),
        Step::Dictation => optional(
            tr("Try dictation"),
            tr("Dictation"),
            tr("Speak instead of typing, in any app. Try it here before you use it elsewhere."),
        ),
        Step::Capture => optional(
            tr("Screenshots and recordings"),
            tr("Screenshots and recordings"),
            if cfg!(target_os = "macos") {
                tr(
                    "Capture an area, a window or the whole screen, record it as a movie or a GIF, and mark it up, with shortcuts that work in any app. Everything stays on this Mac.",
                )
            } else {
                tr(
                    "Capture an area, a window or the whole screen, record it as a movie or a GIF, and mark it up, with shortcuts that work in any app. Everything stays on your computer.",
                )
            },
        ),
        Step::Annotate => optional(
            tr("Show your screen"),
            tr("Show"),
            tr(
                "Record your screen while you draw and talk, to show something to a person or a coding agent.",
            ),
        ),
        Step::Final => Words {
            eyebrow: None,
            title: if installing {
                tr("Almost ready")
            } else {
                tr("Ready to go")
            },
            done: SharedString::default(),
            about: None,
            optional: false,
        },
    }
}

fn go(id: &'static str, label: SharedString, can: bool, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    big(id, label)
        .bg(colors.bg_contrast)
        .text_color(colors.text_contrast)
        .map(|view| {
            if can {
                view.cursor_pointer().hover(|view| view.opacity(0.9))
            } else {
                view.opacity(0.4)
            }
        })
}

fn quiet(id: &'static str, label: SharedString, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    big(id, label)
        .text_color(colors.text_muted)
        .cursor_pointer()
        .hover(|view| view.text_color(colors.text_base))
}

fn big(id: &'static str, label: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(|| id.into())
        .a11y_button(label.clone())
        .self_start()
        .flex_shrink_0()
        .px_6()
        .py(px(10.))
        .rounded(radius::LG)
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(MEDIUM)
        .child(label)
}

fn bar(id: &'static str, name: SharedString, done: u8, window: &Window) -> impl IntoElement {
    let colors = theme(window);
    let done = done.min(100);
    div()
        .id(id)
        .role(gpui::Role::ProgressIndicator)
        .aria_label(fill(tr("Installing {name}"), "name", &name))
        .aria_numeric_value(f64::from(done))
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .w_full()
        .h(px(4.))
        .rounded(radius::FULL)
        .bg(colors.layer_2)
        .child(
            div()
                .h_full()
                .w(gpui::relative(f32::from(done) / 100.))
                .rounded(radius::FULL)
                .bg(colors.text_base),
        )
}

fn chosen_model_line(chosen: Option<&Chosen>, window: &Window) -> AnyElement {
    let colors = theme(window);
    let dot = div().size_2().flex_shrink_0().rounded(radius::FULL);
    let line = div().flex().min_w_0().items_center().gap_2();
    let Some(chosen) = chosen else {
        return line
            .text_color(colors.text_muted)
            .child(
                dot.border_1()
                    .border_dashed()
                    .border_color(colors.text_faint),
            )
            .child(tr("Choose a model to continue"))
            .into_any_element();
    };
    let broken = matches!(chosen.state, status::State::Broken(_));
    let dot = match chosen.state {
        status::State::Ready => dot.bg(colors.text_base),
        status::State::Broken(_) => dot.bg(colors.danger),
        _ => dot.border_1().border_color(colors.text_faint),
    };
    line.child(dot)
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap_x_1()
                .child(div().text_color(colors.text_faint).child(tr("Chosen:")))
                .child(format!("{} ·", chosen.name()))
                .child(
                    div()
                        .when(broken, |view| view.text_color(colors.danger))
                        .child(chosen.says()),
                ),
        )
        .into_any_element()
}

/// Nothing is downloaded until the person asks.
fn offer(window: &Window, cx: &App) -> Option<AnyElement> {
    let entry = offered(cx)?;
    let colors = theme(window);
    let model = Model::Text(entry.info.id);
    let label = fill(
        tr("Download {name} ({size})"),
        "name",
        &entry.info.display_name,
    );
    let label = fill(label, "size", &kit::size(entry.info.size_bytes));
    Some(
        raise(div(), window)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_2()
            .p_3()
            .rounded(radius::LG)
            .bg(colors.surface_raised_base)
            .text_size(px(14.))
            .line_height(px(20.))
            .child(
                div()
                    .min_w(px(256.))
                    .flex_1()
                    .child(
                        div()
                            .font_weight(MEDIUM)
                            .child(if cfg!(target_os = "macos") {
                                tr("Run Intelligence on this Mac")
                            } else {
                                tr("Run Intelligence on this computer")
                            }),
                    )
                    .child(div().text_color(colors.text_muted).child(tr(
                        "A built-in model writes summaries and titles without sending your meetings anywhere.",
                    ))),
            )
            .child(
                text_button("setup-builtin", label, window).on_click(move |_, _, cx| {
                    let model = model.clone();
                    models(cx).update(cx, |it, cx| it.download(model, For::Notes, cx));
                }),
            )
            .into_any_element(),
    )
}

impl Render for Onboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let speech = chosen(Kind::Speech, cx);
        let text = chosen(Kind::Text, cx);
        self.look_for_missing(speech.is_some(), text.is_some(), cx);
        let mut install = install(cx);
        let installing = install.is_some();
        let mut sections = Vec::new();
        let current = self.current();
        let library = if self.again {
            None
        } else {
            library(window, cx)
        };
        for step in steps().into_iter().filter(|step| *step <= current) {
            let words = words(step, speech.as_ref(), text.as_ref(), installing);
            let body = if step != current {
                None
            } else {
                Some(match step {
                    Step::Permissions => self.permissions(window, cx),
                    Step::Transcription => self.transcription(speech.as_ref(), window, cx),
                    Step::Intelligence => {
                        self.intelligence(speech.as_ref(), text.as_ref(), window, cx)
                    }
                    Step::Final => div()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .child(community(window))
                        .child(self.last(install.take(), window, cx))
                        .into_any_element(),
                    _ => self.rows(step, speech.as_ref(), window, cx),
                })
            };
            sections.push(self.section(step, words, body, window, cx));
        }
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(colors.card)
            .child(
                img("pictures/onboarding.jpg")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover)
                    .grayscale(true)
                    .opacity(0.2),
            )
            .child(self.render_top(window, cx))
            .child(
                div()
                    .id("setup-welcome")
                    .a11y_heading(tr("Welcome to Librelog"), 1)
                    .flex_shrink_0()
                    .px_12()
                    .pt_4()
                    .pb_8()
                    .text_size(px(36.))
                    .line_height(px(36.))
                    .font_weight(MEDIUM)
                    .child(tr("Welcome to Librelog")),
            )
            .child(
                div()
                    .id("setup-steps")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px_12()
                    .pb_8()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children(library)
                    .children(
                        sections
                            .into_iter()
                            .map(|section| div().flex_shrink_0().w_full().child(section)),
                    ),
            )
            .child(self.overlays.clone())
    }
}

/// The preview starts empty beside an app that has a library.
fn library(window: &Window, cx: &mut App) -> Option<Div> {
    let colors = theme(window);
    let offer = super::bring::offer(window, cx)?;
    let title = tr("Bring your Librelog library");
    Some(
        raise(div(), window)
            .debug_selector(|| "setup-library".into())
            .flex_shrink_0()
            .max_w(px(WIDTH))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(radius::LG)
            .bg(colors.surface_raised_base)
            .child(
                div()
                    .id("setup-library-title")
                    .a11y_heading(title.clone(), 2)
                    .text_size(px(14.))
                    .font_weight(MEDIUM)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(colors.text_muted)
                    .child(tr("Adds a copy of the notes, recordings, captures, dictations and settings of the Librelog on this computer. The original is only read, and nothing you have here is changed or deleted.")),
            )
            .child(offer),
    )
}

fn community(window: &Window) -> Div {
    let colors = theme(window);
    div()
        .flex()
        .items_center()
        .gap_3()
        .text_size(px(14.))
        .text_color(colors.text_muted)
        .child(tr("Join our community and stay updated:"))
        .child(
            icon_button("setup-github", "GitHub".into(), "GithubMark", window)
                .on_click(|_, _, cx| cx.open_url(REPOSITORY)),
        )
}
