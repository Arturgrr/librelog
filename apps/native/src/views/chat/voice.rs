//! Speaking to the chat: a question dictated where it is written, and a whole
//! conversation, as `crate::talk` carries it out.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use anlg_dictation_core::fit_to_caret;
use futures::{FutureExt as _, StreamExt as _, channel::mpsc};
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, Div, Entity, Focusable as _, SharedString,
    Subscription, Task, Window, div, prelude::*, px,
};

use super::{ChatView, Mode, message::spinner};
use crate::{
    assistant::{Role, Status, Topic, assistant, texts},
    dictation::{self, Aim, Ear, Hears, Listening, Model, Trouble, dictation},
    i18n::tr,
    permissions::{Permission, permissions},
    recorder::{Phase as Meeting, recorder},
    talk::{self, Conversation, End, State, Talked, Written},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, icon_button, text_button},
        theme::{radius, theme},
        tooltip::tooltip,
    },
};

const LONGEST: Duration = Duration::from_secs(5 * 60);
const TICK: Duration = Duration::from_millis(250);
/// How much of what is written before the caret tells how to go on.
const BEFORE: usize = 1_000;
const BARS: [f32; 14] = [3., 7., 5., 10., 6., 12., 8., 4., 9., 6., 11., 5., 8., 3.];

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Starting,
    Recording(Instant),
    Transcribing,
}

/// Where the dictation started. A change by voice is only for this selection.
#[derive(Clone, Default)]
struct Started {
    at: Range<usize>,
    selected: String,
    before: String,
}

struct Dictating {
    ear: Ear,
    phase: Phase,
    started: Started,
    _work: Task<()>,
}

struct Talking {
    talk: Entity<Conversation>,
    topic: Topic,
    /// The conversation of the chat that it is in.
    of: String,
    _subscriptions: [Subscription; 2],
}

#[derive(Default)]
pub(super) struct Voice {
    dictating: Option<Dictating>,
    talking: Option<Talking>,
    starting: Option<Task<()>>,
}

impl Voice {
    pub fn is_on(&self) -> bool {
        self.dictating.is_some() || self.talking.is_some()
    }
}

/// The last characters of a text.
fn end_of(text: &str) -> &str {
    let at = text.char_indices().rev().nth(BEFORE - 1);
    &text[at.map_or(0, |(at, _)| at)..]
}

/// What to type instead of the selection, and where.
fn fitted(text: &str, at: Range<usize>, said: &str) -> (Range<usize>, String) {
    let before = &text[..at.start];
    let fit = fit_to_caret(said, Some(end_of(before)), at.is_empty());
    // It goes on with the sentence that ended there.
    let start = if fit.join && before.ends_with('.') {
        at.start - 1
    } else {
        at.start
    };
    let mut typed = fit.text;
    let follows = text[at.end..].chars().next();
    let joins = typed.chars().next_back().is_some_and(is_spaced);
    if joins && follows.is_some_and(is_spaced) {
        typed.push(' ');
    }
    (start..at.end, typed)
}

/// A letter or a digit of a language that has spaces between its words.
fn is_spaced(letter: char) -> bool {
    let without_spaces = matches!(letter as u32, 0x0E00..=0x0EFF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF);
    letter.is_alphanumeric() && !without_spaces
}

fn meeting_records(cx: &gpui::App) -> bool {
    recorder(cx).read(cx).phase() != Meeting::Idle
}

fn is_dictating(cx: &gpui::App) -> bool {
    dictation::is_installed(cx) && dictation(cx).read(cx).status().capture.is_some()
}

impl ChatView {
    fn warn(&self, text: SharedString, cx: &mut Context<Self>) {
        self.overlays
            .update(cx, |overlays, cx| overlays.say(text, None, cx));
    }

    fn fail(&self, title: SharedString, why: SharedString, cx: &mut Context<Self>) {
        self.overlays.update(cx, |overlays, cx| {
            overlays.say_failed(format!("{title}. {why}").into(), cx);
        });
    }

    /// Follows what may end the conversation or give it its answer.
    pub(super) fn follow_voice(&mut self, cx: &mut Context<Self>) {
        let mut on = Vec::new();
        if dictation::is_installed(cx) {
            on.push(cx.observe(&dictation(cx), |this, _, cx| {
                if let Some(talking) = &this.voice.talking {
                    let dictates = is_dictating(cx);
                    talking.talk.update(cx, |talk, cx| {
                        if dictates {
                            talk.pause(cx);
                        } else {
                            talk.resume(cx);
                        }
                    });
                }
            }));
        }
        on.push(cx.observe(&recorder(cx), |this, _, cx| {
            if this.voice.talking.is_some() && meeting_records(cx) {
                this.end_talk(cx);
                this.warn(
                    tr("Voice chat ended because a meeting started recording."),
                    cx,
                );
            }
        }));
        on.push(cx.observe(&assistant(cx), |this, _, cx| this.follow_answer(cx)));
        self._subscriptions.extend(on);
    }

    /// The chat is not in sight any more.
    pub(super) fn hush(&mut self, cx: &mut Context<Self>) {
        self.voice.dictating = None;
        self.voice.starting = None;
        self.end_talk(cx);
    }

    fn end_talk(&mut self, cx: &mut Context<Self>) {
        if let Some(talking) = self.voice.talking.take() {
            talking
                .talk
                .update(cx, |talk, cx| talk.end(End::Stopped, cx));
            cx.notify();
        }
    }

    fn dictate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.voice.is_on() {
            return;
        }
        let ear = dictation(cx).read(cx).ear();
        let (heard, mut hears) = mpsc::unbounded();
        let opened = ear.listen(
            Listening::default(),
            Box::new(move |update| {
                let _ = heard.unbounded_send(update);
            }),
        );
        let work = cx.spawn_in(window, async move |this, cx| {
            if opened.await.is_err() {
                let _ = this.update(cx, |this, cx| {
                    this.voice.dictating = None;
                    this.fail(
                        tr("Could not start voice input"),
                        tr(
                            "Check microphone permission and the selected input device, then try again.",
                        ),
                        cx,
                    );
                    cx.notify();
                });
                return;
            }
            let began = Instant::now();
            let _ = this.update(cx, |this, cx| {
                let started = this.where_it_goes(cx);
                if let Some(dictating) = &mut this.voice.dictating {
                    dictating.phase = Phase::Recording(began);
                    dictating.started = started;
                }
                cx.notify();
            });
            while began.elapsed() < LONGEST {
                futures::select_biased! {
                    update = hears.next() => match update {
                        Some(Hears::Muted) => {
                            let _ = this.update(cx, |this, cx| this.warn(tr("Your microphone seems muted. Check its mute switch or input volume."), cx));
                        }
                        Some(Hears::End) | None => break,
                        Some(_) => {}
                    },
                    () = cx.background_executor().timer(TICK).fuse() => {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    }
                }
            }
            let _ = this.update_in(cx, |this, window, cx| this.write_down(window, cx));
        });
        self.voice.dictating = Some(Dictating {
            ear,
            phase: Phase::Starting,
            started: Started::default(),
            _work: work,
        });
        cx.notify();
    }

    fn where_it_goes(&self, cx: &gpui::App) -> Started {
        let buffer = &self.composer.input.read(cx).buffer;
        let at = buffer.selection();
        let selected = &buffer.text[at.clone()];
        // A name in it stands for more than its letters.
        let names = !self.composer.mentions(selected).is_empty();
        Started {
            selected: if names {
                String::new()
            } else {
                selected.to_owned()
            },
            before: end_of(&buffer.text[..at.start]).to_owned(),
            at,
        }
    }

    fn write_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dictating) = &mut self.voice.dictating else {
            return;
        };
        if !matches!(dictating.phase, Phase::Recording(_)) {
            return;
        }
        dictating.phase = Phase::Transcribing;
        let (ear, started) = (dictating.ear.clone(), dictating.started.clone());
        dictating._work = cx.spawn_in(window, async move |this, cx| {
            let written = async {
                let words = ear.take(Model::Notes).await?;
                if words.interrupted {
                    let _ = this.update(cx, |this, cx| {
                        this.warn(
                            tr("The microphone stopped. Transcribing what was recorded."),
                            cx,
                        );
                    });
                }
                let some = |text: &String| (!text.is_empty()).then(|| text.clone());
                let aim = Aim {
                    selection: some(&started.selected),
                    before: some(&started.before),
                };
                ear.refine(words.text, aim).await
            }
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.voice.dictating = None;
                match written {
                    Ok(refined) => {
                        if refined.edit {
                            this.change_selection(started, &refined.text, cx);
                        } else {
                            this.type_here(refined.text.trim(), cx);
                        }
                        if let Some(notice) = refined.notice {
                            this.warn(notice, cx);
                        }
                    }
                    Err(Trouble::Stopped) => {}
                    Err(Trouble::NothingHeard) => this.warn(
                        format!(
                            "{}. {}",
                            tr("No speech detected"),
                            tr("Try speaking a little closer to the microphone.")
                        )
                        .into(),
                        cx,
                    ),
                    Err(trouble @ Trouble::EditFailed) => this.warn(trouble.text(), cx),
                    Err(trouble) => {
                        this.fail(tr("Could not transcribe voice input"), trouble.text(), cx)
                    }
                }
                let focus = this.composer.input.focus_handle(cx);
                focus.focus(window, cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    fn put_over(&mut self, at: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.composer.input.update(cx, |input, cx| {
            input.buffer.move_to(at.start, false);
            input.buffer.move_to(at.end, true);
            input.insert(text, cx);
        });
    }

    fn change_selection(&mut self, started: Started, text: &str, cx: &mut Context<Self>) {
        let now = self.composer.input.read(cx).buffer.text.clone();
        if now.get(started.at.clone()) == Some(&*started.selected) {
            self.put_over(started.at, text, cx);
        } else {
            self.warn(
                tr("The selected text changed while you spoke, so it was left as it was."),
                cx,
            );
        }
    }

    /// At the caret as it is now, in the way that the text before it asks for.
    fn type_here(&mut self, said: &str, cx: &mut Context<Self>) {
        let buffer = &self.composer.input.read(cx).buffer;
        let (at, text) = fitted(&buffer.text, buffer.selection(), said);
        self.put_over(at, &text, cx);
    }

    /// Talks with the chat, from its button or the shortcut.
    pub fn talk(&mut self, cx: &mut Context<Self>) {
        if self.voice.talking.is_some() || self.voice.starting.is_some() || !talk::is_installed(cx)
        {
            return;
        }
        if meeting_records(cx) {
            self.warn(
                tr(
                    "Voice chat isn't available while a meeting records, so the meeting keeps the microphone.",
                ),
                cx,
            );
            return;
        }
        if is_dictating(cx) || self.voice.dictating.is_some() {
            self.warn(tr("Finish dictating before you start a voice chat."), cx);
            return;
        }
        // Only looked at: talking over an answer is not worth asking for it.
        let given = permissions(cx).read(cx).check(Permission::SystemAudio, cx);
        self.voice.starting = Some(cx.spawn(async move |this, cx| {
            let given = given.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(starting) = this.voice.starting.take() {
                    starting.detach();
                }
                this.begin_talk(given, cx);
            });
        }));
    }

    fn begin_talk(&mut self, can_interrupt: bool, cx: &mut Context<Self>) {
        // These may have begun while it was found out.
        let taken = meeting_records(cx) || is_dictating(cx) || self.voice.is_on();
        if taken || self.mode() == Mode::Closed {
            return;
        }
        let Some(talk) = talk::enter(can_interrupt, cx) else {
            self.fail(
                tr("This computer has no voice to read answers aloud"),
                tr(
                    "Install one in your system's settings. On Linux, install speech-dispatcher or espeak-ng.",
                ),
                cx,
            );
            return;
        };
        let topic = self.topic();
        self.voice.talking = Some(Talking {
            of: assistant(cx).read(cx).talk(topic).id.clone(),
            topic,
            _subscriptions: [
                cx.observe(&talk, |_, _, cx| cx.notify()),
                cx.subscribe(&talk, |this, _, event, cx| this.talked(event, cx)),
            ],
            talk,
        });
        self.follow_answer(cx);
        cx.notify();
    }

    fn talked(&mut self, event: &Talked, cx: &mut Context<Self>) {
        match event {
            Talked::Asked(text) => self.send(text.clone(), Vec::new(), cx),
            Talked::Unwanted => {
                if let Some(topic) = self.voice.talking.as_ref().map(|it| it.topic) {
                    assistant(cx).update(cx, |assistant, cx| assistant.stop(topic, cx));
                }
            }
            Talked::Muted => self.warn(
                tr("Your microphone seems muted. Check its mute switch or input volume."),
                cx,
            ),
            Talked::Ended(end) => {
                self.voice.talking = None;
                match end {
                    End::Stopped => {}
                    End::Quiet => {
                        self.warn(tr("Voice chat ended because nobody was talking."), cx);
                    }
                    End::Failed(why) => self.fail(tr("Voice chat ended"), why.clone(), cx),
                }
                cx.notify();
            }
        }
    }

    fn follow_answer(&mut self, cx: &mut Context<Self>) {
        let Some(talking) = &self.voice.talking else {
            return;
        };
        let assistant = assistant(cx);
        let assistant = assistant.read(cx);
        let chat = assistant.talk(talking.topic);
        if chat.id != talking.of || talking.topic != self.topic() {
            self.end_talk(cx);
            return;
        }
        let last = chat
            .messages
            .last()
            .filter(|message| message.role == Role::Assistant);
        let written = Written {
            id: last.map(|message| message.id.clone()),
            text: last.map_or_else(String::new, |message| {
                texts(&message.parts).collect::<Vec<_>>().join("\n\n")
            }),
            done: !chat.is_busy(),
            failed: (chat.status == Status::Failed).then(|| {
                let error = chat.error.clone();
                error.unwrap_or_else(|| tr("Something went wrong"))
            }),
        };
        let talk = talking.talk.clone();
        talk.update(cx, |talk, cx| talk.answer(written, cx));
    }

    /// The buttons that begin to hear the person.
    pub(super) fn voice_buttons(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut buttons = Vec::new();
        if !dictation::is_installed(cx) {
            return buttons;
        }
        if talk::is_installed(cx) && (self.mode() == Mode::Panel || !self.composer.has_draft(cx)) {
            let label = tr("Talk with the chat");
            buttons.push(
                icon_button("chat-talk", label.clone(), "AudioWaveformIcon", window)
                    .tooltip(tooltip(label, None))
                    .on_click(cx.listener(|this, _, _, cx| this.talk(cx)))
                    .into_any_element(),
            );
        }
        let label = tr("Start voice input");
        buttons.push(
            icon_button("chat-dictate", label.clone(), "Mic01Icon", window)
                .tooltip(tooltip(label, None))
                .on_click(cx.listener(|this, _, window, cx| this.dictate(window, cx)))
                .into_any_element(),
        );
        buttons
    }

    /// What is heard, under what is written.
    pub(super) fn render_voice(
        &self,
        send: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if let Some(talking) = &self.voice.talking {
            return Some(render_talk(&talking.talk, window, cx));
        }
        let phase = self.voice.dictating.as_ref()?.phase;
        let colors = theme(window);
        let recording = match phase {
            Phase::Recording(began) => Some(began.elapsed().min(LONGEST).as_secs()),
            _ => None,
        };
        let sound = div().min_w_0().flex_1().flex().items_center();
        let sound = if recording.is_some() {
            let bars = BARS.into_iter().enumerate().map(|(at, height)| {
                div()
                    .w(px(1.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(colors.text_muted.opacity(0.55))
                    .with_animation(
                        ("chat-wave", at),
                        Animation::new(Duration::from_millis(700)).repeat(),
                        move |view, part| {
                            let part = part + at as f32 * 0.1;
                            let up = (part * std::f32::consts::PI).sin().powi(2);
                            view.h(px(height * (0.45 + 0.55 * up)))
                        },
                    )
            });
            sound.gap(px(3.)).children(bars)
        } else {
            sound
                .gap_2()
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(spinner("chat-voice-wait", px(14.), window))
                .child(if phase == Phase::Starting {
                    tr("Starting…")
                } else {
                    tr("Transcribing…")
                })
        };
        let time = recording.map(|seconds| {
            div()
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(format!("{}:{:02}", seconds / 60, seconds % 60))
        });
        let stop = icon_button(
            "chat-voice-stop",
            match phase {
                Phase::Starting => tr("Starting voice input"),
                Phase::Recording(_) => tr("Stop voice input"),
                Phase::Transcribing => tr("Transcribing voice input"),
            },
            "SquareIcon",
            window,
        )
        .rounded(radius::MD)
        .bg(colors.layer_2)
        .map(|view| {
            if recording.is_some() {
                view.on_click(cx.listener(|this, _, window, cx| this.write_down(window, cx)))
            } else {
                view.opacity(0.6)
            }
        });
        Some(
            div()
                .min_h_7()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(sound)
                .children(time)
                .child(stop)
                .children(send),
        )
    }

    #[cfg(test)]
    pub fn written(&self, cx: &gpui::App) -> String {
        self.composer.input.read(cx).buffer.text.clone()
    }

    #[cfg(feature = "test-support")]
    pub fn hears_nobody(&mut self, cx: &mut Context<Self>) {
        self.hush(cx);
    }

    /// The chat with someone being heard, for the pictures.
    #[cfg(feature = "test-support")]
    pub fn hears_since(&mut self, seconds: u64, cx: &mut Context<Self>) {
        let mut started = Dictating {
            ear: dictation(cx).read(cx).ear(),
            phase: Phase::Starting,
            started: Started::default(),
            _work: Task::ready(()),
        };
        started.phase = Phase::Recording(Instant::now() - Duration::from_secs(seconds));
        self.voice.dictating = Some(started);
        cx.notify();
    }
}

fn render_talk(talk: &Entity<Conversation>, window: &Window, cx: &mut Context<ChatView>) -> Div {
    let colors = theme(window);
    let state = talk.read(cx).state();
    let text = match state {
        State::Starting => tr("Opening the microphone…"),
        State::Listening => tr("Listening. Say something."),
        State::Hearing => tr("Listening to you…"),
        State::Thinking => tr("Thinking…"),
        State::Speaking => tr("Speaking…"),
        State::Paused => tr("Paused while you dictate"),
    };
    let sign = match state {
        State::Starting | State::Thinking => spinner("chat-talk-wait", px(16.), window),
        State::Speaking => icon("VolumeHighIcon", px(16.), colors.text_base).into_any_element(),
        State::Hearing => icon("Mic01Icon", px(16.), colors.primary).into_any_element(),
        State::Paused => div()
            .opacity(0.45)
            .child(icon("Mic01Icon", px(16.), colors.text_muted))
            .into_any_element(),
        State::Listening => icon("Mic01Icon", px(16.), colors.text_base).into_any_element(),
    };
    let (cut, end) = (talk.clone(), talk.clone());
    let answers = matches!(state, State::Speaking | State::Thinking);
    let label = tr("Stop the answer and listen");
    div()
        .min_h_8()
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id("chat-talk-state")
                .a11y_status(text.clone(), false)
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_2()
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(sign)
                .child(div().min_w_0().truncate().child(text)),
        )
        .when(answers, |view| {
            view.child(
                icon_button("chat-talk-cut", label.clone(), "SquareIcon", window)
                    .tooltip(tooltip(label, None))
                    .on_click(move |_, _, cx| cut.update(cx, |talk, cx| talk.interrupt(cx))),
            )
        })
        .child(
            text_button("chat-talk-end", tr("End"), window)
                .on_click(move |_, _, cx| end.update(cx, |talk, cx| talk.end(End::Stopped, cx))),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_goes_on_from_the_text() {
        let typed = |text: &str, at: Range<usize>, said| {
            let (at, new) = fitted(text, at, said);
            let mut text = text.to_owned();
            text.replace_range(at, &new);
            text
        };
        assert_eq!(typed("", 0..0, "Hello there."), "Hello there.");
        assert_eq!(typed("What did", 8..8, "Ana say?"), "What did Ana say?");
        assert_eq!(typed("Say hi now", 4..6, "bye"), "Say bye now");
        assert_eq!(typed("now", 0..0, "Right"), "Right now");
        assert_eq!(typed("今日", 0..0, "明日"), "明日今日");
    }

    #[test]
    fn only_the_end_of_a_long_text_is_read() {
        let long = "é".repeat(BEFORE + 5);
        assert_eq!(end_of(&long).chars().count(), BEFORE);
        assert_eq!(end_of("short"), "short");
    }
}
