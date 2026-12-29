mod chosen;
mod edits;
mod menu;
mod moments;
mod trim;
mod versions;
mod voices;
mod words;

use std::{cell::Cell, collections::HashMap, ops::Range, path::PathBuf, rc::Rc, time::Duration};

use anlg_fs_sync_core::audio::AudioPeaks;
use gpui::{
    App, AppContext as _, Bounds, ClickEvent, ClipboardItem, Context, Entity, EventEmitter,
    FocusHandle, Focusable, FollowMode, Hsla, KeyDownEvent, ListAlignment, ListOffset, ListState,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    Rgba, SharedString, Subscription, Window, canvas, div, fill, list, point, prelude::*, px, size,
};

use self::{
    chosen::Chosen,
    edits::Edit,
    moments::Moments,
    words::{Layouts, Words},
};
use super::{
    dialog::Dialog,
    find::Query,
    menu::MenuItem,
    note::{is_wide, note_width},
    overlays::{Anchor, Overlays, succeeded},
    speaker_picker::SpeakerPicker,
};
use crate::{
    audio::{Player, PlayerEvent, State},
    i18n::tr,
    recorder::{Recorder, recorder},
    store::{self, Part, Reach, Spoke, Store, Transcript, Turn},
    transcriber::transcriber,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, empty_state, icon, icon_button, mono},
        theme::{MONO, Theme, is_dark, radius, theme},
    },
    voiceprints,
};

const RATES: [f32; 9] = [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2., 2.5, 3.];
const BAR: f32 = 3.;
const GAP: f32 = 2.;
pub(super) const WAVE: f32 = 24.;
/// How far the arrow keys go in the recording.
pub(super) const JUMP: Duration = Duration::from_secs(5);

pub enum MeetingEvent {
    RecordingChanged,
}

/// What was said in a meeting, and its recording.
pub struct MeetingView {
    note: String,
    overlays: Entity<Overlays>,
    transcript: Rc<Transcript>,
    turns: ListState,
    /// Whether the turns were measured in a note that fills the window.
    wide: bool,
    layouts: Layouts,
    words: Words,
    chosen: Chosen,
    editing: bool,
    edits: HashMap<String, Edit>,
    /// Someone is asked who says the rest of a turn.
    splitting: bool,
    /// The lists over the transcript that are closed.
    shut: Vec<Moments>,
    query: Query,
    /// Where what is looked for is: the turn, and the part of its text.
    hits: Vec<(usize, Range<usize>)>,
    hit: usize,
    /// The turn that was playing, to follow it.
    playing: Option<usize>,
    /// What was just said, after the last turn, while the meeting is recorded.
    fresh: Option<Vec<String>>,
    /// Up to when the turns have what was said.
    written_through: i64,
    player: Option<Entity<Player>>,
    wave: Rc<Cell<Bounds<Pixels>>>,
    /// The part of the recording the pointer holds, before it is let go.
    held: Option<f32>,
    rates: Anchor,
    focus: FocusHandle,
    _player: Option<[Subscription; 2]>,
    _transcriber: Subscription,
    _recorder: Subscription,
}

impl EventEmitter<MeetingEvent> for MeetingView {}

impl Focusable for MeetingView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MeetingView {
    pub fn new(note: String, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            note,
            overlays,
            transcript: Rc::default(),
            turns: ListState::new(0, ListAlignment::Top, px(800.)),
            wide: false,
            layouts: Layouts::default(),
            words: Words::default(),
            chosen: Chosen::default(),
            editing: false,
            edits: HashMap::new(),
            splitting: false,
            shut: Vec::new(),
            query: Query::default(),
            hits: Vec::new(),
            hit: 0,
            playing: None,
            fresh: None,
            written_through: 0,
            player: None,
            wave: Rc::default(),
            held: None,
            rates: Anchor::default(),
            focus: cx.focus_handle(),
            _player: None,
            _transcriber: cx.observe(&transcriber(cx), |_, _, cx| cx.notify()),
            _recorder: cx.observe(&recorder(cx), Self::listen),
        };
        view.listen(recorder(cx), cx);
        view
    }

    /// Shows what is being said, and keeps its end in sight unless the person
    /// scrolled away.
    fn listen(&mut self, recorder: Entity<Recorder>, cx: &mut Context<Self>) {
        let recorder = recorder.read(cx);
        let fresh = recorder
            .hears(&self.note)
            .then(|| recorder.just_said(self.written_through));
        if fresh == self.fresh {
            return;
        }
        let last = self.transcript.turns.len();
        if self.fresh.is_some() != fresh.is_some() {
            self.written_through = 0;
            self.turns.set_follow_mode(if fresh.is_some() {
                FollowMode::Tail
            } else {
                FollowMode::Normal
            });
        }
        self.turns.splice(
            last..last + usize::from(self.fresh.is_some()),
            usize::from(fresh.is_some()),
        );
        self.fresh = fresh;
        cx.notify();
    }

    pub fn has_recording(&self) -> bool {
        self.player.is_some()
    }

    pub fn transcript(&self) -> Rc<Transcript> {
        self.transcript.clone()
    }

    #[cfg(test)]
    pub(super) fn player(&self) -> Option<&Entity<Player>> {
        self.player.as_ref()
    }

    pub fn show(
        &mut self,
        transcript: Transcript,
        recording: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let (old, new) = (&self.transcript.turns, &transcript.turns);
        let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        if same < old.len() || same < new.len() {
            self.turns.splice(same..old.len(), new.len() - same);
            self.words.clear();
        }
        self.transcript = Rc::new(transcript);
        self.follow_edits(cx);
        self.follow_chosen();
        self.search(cx);
        if !self.can_edit(cx) {
            self.editing = false;
        }
        let recorder = recorder(cx);
        if recorder.read(cx).hears(&self.note) {
            self.written_through = recorder.read(cx).saved_through();
            self.listen(recorder, cx);
        }
        let playing = self
            .player
            .as_ref()
            .map(|player| player.read(cx).path().to_owned());
        if playing != recording {
            self.player = recording.map(|path| {
                let waveform = cx.global::<Store>().waveform(&self.note);
                cx.new(|cx| Player::new(path, waveform, cx))
            });
            self._player = self.player.as_ref().map(|player| {
                [
                    cx.observe(player, Self::follow_player),
                    cx.subscribe(player, |this, _, event, cx| match event {
                        PlayerEvent::Failed => this.overlays.update(cx, |overlays, cx| {
                            overlays.say_failed(tr("Could not play the recording."), cx);
                        }),
                    }),
                ]
            });
        }
        cx.notify();
    }

    /// Brings what was said at a time into sight, and the recording to it.
    pub fn show_moment(&mut self, ms: i64, cx: &mut Context<Self>) {
        // A time to the second can be a bit before its words.
        let began = |turn: &store::Turn| turn.words.first().is_some_and(|it| it.start <= ms + 999);
        let turn = self.transcript.turns.iter().rposition(began).unwrap_or(0);
        self.turns.scroll_to(ListOffset {
            item_ix: turn,
            offset_in_item: px(0.),
        });
        let place = Duration::from_millis(ms.max(0) as u64);
        self.with_player(cx, |player, cx| player.seek(place, cx));
        cx.notify();
    }

    /// Keeps the turn that plays in sight.
    fn follow_player(&mut self, player: Entity<Player>, cx: &mut Context<Self>) {
        cx.notify();
        if player.read(cx).state() != State::Playing {
            return;
        }
        let Some(now) = self.playing_at(cx) else {
            return;
        };
        let started = |turn: &Turn| turn.words.first().is_some_and(|word| word.start <= now);
        let index = self.transcript.turns.iter().rposition(started);
        if index != self.playing {
            self.playing = index;
            if let Some(index) = index {
                self.turns.scroll_to_reveal_item(index);
            }
        }
    }

    /// How far the recording was played.
    fn playing_at(&self, cx: &App) -> Option<i64> {
        let position = self.player.as_ref()?.read(cx).position();
        (!position.is_zero()).then_some(position.as_millis() as i64)
    }

    /// Looks for a text in the turns, and says how many places have it.
    pub fn find(&mut self, query: Query, at: usize, cx: &mut Context<Self>) -> usize {
        let moved = (&self.query, self.hit) != (&query, at);
        (self.query, self.hit) = (query, at);
        self.search(cx);
        if moved && let Some((turn, _)) = self.hits.get(self.hit) {
            self.turns.scroll_to_reveal_item(*turn);
        }
        cx.notify();
        self.hits.len()
    }

    fn search(&mut self, _: &mut Context<Self>) {
        let turns = self.transcript.turns.iter().enumerate();
        self.hits = turns
            .flat_map(|(index, turn)| {
                let places = self.query.places(&turn.text);
                places.into_iter().map(move |place| (index, place))
            })
            .collect();
        self.hit = self.hit.min(self.hits.len().saturating_sub(1));
    }

    /// Says so when what was asked for doesn't end well.
    fn watch(&self, work: tokio::task::JoinHandle<anyhow::Result<()>>, cx: &mut Context<Self>) {
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Something went wrong"), cx);
        });
    }

    /// Says who spoke, which makes a contact of a new name.
    fn name(&self, parts: Vec<Part>, who: Spoke, reach: Reach, cx: &mut Context<Self>) {
        let note = self.note.clone();
        let voices = voiceprints::voices(cx).filter(|_| reach == Reach::Voice);
        let work = cx.global::<Store>().spawn(move |db| async move {
            let human = store::speaker_contact(&db, &note, who).await?;
            store::name_voice(&db, &note, &parts, &human, reach, true).await?;
            if let Some(voices) = voices {
                for part in &parts {
                    voiceprints::remember(&voices, &part.transcript, &part.key, &human).await;
                }
            }
            anyhow::Ok(())
        });
        self.watch(work, cx);
    }

    fn ask_who_spoke(
        &self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(part) = self
            .transcript
            .turns
            .get(index)
            .and_then(|turn| turn.part.clone())
        else {
            return;
        };
        let (view, numbered) = (cx.weak_entity(), part.key.speaker_index.is_some());
        let picker = cx.new(|cx| {
            SpeakerPicker::new(
                &self.note,
                numbered,
                move |who, _, reach, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.name(vec![part.clone()], who, reach, cx);
                    });
                },
                cx,
            )
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    pub fn transcribe(&self, cx: &mut Context<Self>) {
        let note = self.note.clone();
        transcriber(cx).update(cx, |transcriber, cx| transcriber.start(note, None, cx));
    }

    fn with_player(
        &self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Player, &mut Context<Player>),
    ) {
        if let Some(player) = &self.player {
            player.update(cx, change);
        }
    }

    fn stop_playing(&self, cx: &mut Context<Self>) {
        self.with_player(cx, Player::stop);
    }

    /// Another file took the place of the recording, maybe with its name.
    fn recording_changed(&mut self, cx: &mut Context<Self>) {
        (self.player, self._player) = (None, None);
        cx.emit(MeetingEvent::RecordingChanged);
        cx.notify();
    }

    fn play_from(&self, time: i64, cx: &mut Context<Self>) {
        let place = Duration::from_millis(time.max(0) as u64);
        self.with_player(cx, |player, cx| player.play_from(place, cx));
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.words_key(event, cx) {
            cx.stop_propagation();
            return;
        }
        if event.keystroke.modifiers.modified() || self.player.is_none() {
            return;
        }
        match event.keystroke.key.as_str() {
            "space" => self.with_player(cx, Player::toggle),
            "left" => self.with_player(cx, |player, cx| {
                player.seek(player.position().saturating_sub(JUMP), cx);
            }),
            "right" => self.with_player(cx, |player, cx| {
                player.seek(player.position() + JUMP, cx);
            }),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn open_turn_menu(
        &self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(turn) = self.transcript.turns.get(index) else {
            return;
        };
        let mut items = Vec::new();
        if let (Some(_), Some(first)) = (&self.player, turn.words.first()) {
            let (view, start) = (cx.weak_entity(), first.start);
            items.push(MenuItem::new(
                "PlayIcon",
                tr("Play from here"),
                move |_, cx| {
                    let _ = view.update(cx, |view, cx| view.play_from(start, cx));
                },
            ));
        }
        let text = written(turn);
        items.push(MenuItem::new("CopyIcon", tr("Copy"), move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }));
        let view = cx.weak_entity();
        items.push(MenuItem::new("CopyIcon", tr("Copy all"), move |_, cx| {
            let _ = view.update(cx, |view, cx| view.copy_all(cx));
        }));
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn open_player_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(player) = &self.player else {
            return;
        };
        let item = |icon, label, change: fn(&mut Player, &mut Context<Player>)| {
            let player = player.downgrade();
            MenuItem::new(icon, label, move |_, cx| {
                let _ = player.update(cx, change);
            })
        };
        let state = player.read(cx).state();
        let mut items = vec![match state {
            State::Playing => item("PauseIcon", tr("Pause"), Player::pause),
            State::Paused => item("PlayIcon", tr("Resume"), Player::play),
            State::Stopped => item("PlayIcon", tr("Play"), Player::play),
        }];
        if state != State::Stopped {
            items.push(item("SquareIcon", tr("Stop"), Player::stop));
        }
        let view = cx.weak_entity();
        if transcriber(cx).read(cx).progress(&self.note).is_none() {
            let label = if self.transcript.turns.is_empty() {
                tr("Transcribe")
            } else {
                tr("Re-transcribe")
            };
            let view = view.clone();
            items.push(
                MenuItem::new("RotateCcwIcon", label, move |_, cx| {
                    let _ = view.update(cx, |view, cx| view.transcribe(cx));
                })
                .apart(),
            );
        }
        items.push(
            MenuItem::new("TrashIcon", tr("Delete recording"), move |window, cx| {
                let _ = view.update(cx, |view, cx| view.ask_delete(window, cx));
            })
            .danger()
            .apart(),
        );
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn open_rates(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(player) = &self.player {
            open_rates(player, &self.rates, &self.overlays, window, cx);
        }
    }

    pub fn ask_delete(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (note, view) = (self.note.clone(), cx.weak_entity());
        let run = move |_: String, _: &mut Window, cx: &mut gpui::App| {
            // An open file can't be deleted everywhere.
            let _ = view.update(cx, |view, cx| view.with_player(cx, Player::stop));
            let store = cx.global::<Store>();
            let (files, waveform) = (store.files(), store.waveform(&note));
            let (note, view) = (note.clone(), view.clone());
            let work = store.spawn(move |db| async move {
                store::delete_recording(&db, &files, &note).await?;
                let _ = std::fs::remove_file(waveform);
                anyhow::Ok(())
            });
            cx.spawn(async move |cx| {
                if !succeeded(work).await {
                    return Err(tr("Could not delete the recording."));
                }
                let _ = view.update(cx, |_, cx| cx.emit(MeetingEvent::RecordingChanged));
                Ok(())
            })
        };
        let dialog = cx.new(|cx| {
            Dialog::new(
                tr("Delete recording"),
                tr("The recording is deleted from this computer. The transcript stays."),
                tr("Delete recording"),
                Rc::new(run),
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    /// The part of the recording that is at a place of the window.
    fn part_at(&self, position: Point<Pixels>) -> f32 {
        let wave = self.wave.get();
        ((position.x - wave.left()) / wave.size.width.max(px(1.))).clamp(0., 1.)
    }

    fn let_go(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(part) = self.held.take() {
            self.with_player(cx, |player, cx| {
                player.seek(player.duration().mul_f32(part), cx);
            });
            cx.notify();
        }
    }

    fn render_player(
        &self,
        player: &Entity<Player>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let player = player.read(cx);
        let total = player.duration();
        let position = match self.held {
            Some(part) => total.mul_f32(part),
            None => player.position(),
        };
        let (sign, action) = if player.state() == State::Playing {
            ("PauseIcon", tr("Pause"))
        } else {
            ("PlayIcon", tr("Play"))
        };
        let part = if total.is_zero() {
            0.
        } else {
            position.as_secs_f32() / total.as_secs_f32()
        };
        div()
            .id("player")
            .debug_selector(|| "player".into())
            .w_full()
            .max_w(note_width(cx))
            .rounded(radius::LG)
            .border(px(0.5))
            .border_color(colors.border_base)
            .bg(colors.card)
            .py(px(6.))
            .pl(px(6.))
            .pr_3()
            .flex()
            .items_center()
            .gap_2()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_player_menu(event.position, window, cx);
                }),
            )
            .child(
                div()
                    .id("play")
                    .debug_selector(|| "play".into())
                    .a11y_button(action)
                    .size_7()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::MD)
                    .border(px(0.5))
                    .border_color(colors.border_strong)
                    .bg(colors.bg_button_neutral)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.layer_2))
                    .active(|view| view.bg(colors.layer_3))
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.with_player(cx, Player::toggle);
                    }))
                    .child(icon(sign, px(14.), colors.icon_base)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(MONO)
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(format!("{}/{}", clock(position), clock(total))),
            )
            .child(
                rate_button(player.rate(), &self.rates, window)
                    .on_click(cx.listener(|this, _, window, cx| this.open_rates(window, cx))),
            )
            .child(self.render_wave(player, part, window, cx))
    }

    fn render_wave(
        &self,
        player: &Player,
        part: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let area = self.wave.clone();
        let peaks = player.peaks().cloned();
        div()
            .id("wave")
            .debug_selector(|| "wave".into())
            .role(gpui::Role::Slider)
            .aria_label(tr("Playback"))
            .aria_value(clock(player.position()))
            .flex_1()
            .min_w_0()
            .h(px(WAVE))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.held = Some(this.part_at(event.position));
                    cx.notify();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::let_go))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::let_go))
            .child(wave(peaks, part, area, colors).size_full())
    }

    /// What the meeting shows while its recording is transcribed.
    fn render_progress(
        &self,
        progress: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let work = transcriber(cx).read(cx);
        let label = if work.is_importing(&self.note) {
            tr("Importing audio...")
        } else if work.is_separating(&self.note) {
            tr("Separating speakers...")
        } else {
            tr("Transcribing…")
        };
        div()
            .id("transcribing")
            .debug_selector(|| "transcribing".into())
            .a11y_status(label.clone(), false)
            .w_full()
            .max_w(note_width(cx))
            .flex()
            .items_center()
            .gap_2()
            .text_size(TEXT)
            .text_color(colors.text_muted)
            .child(label)
            .when(progress > 0., |view| {
                view.child(mono(format!("{:.0}%", progress * 100.)))
            })
            .child(
                div()
                    .flex_1()
                    .h(px(BAR))
                    .rounded(radius::FULL)
                    .bg(colors.layer_3)
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(progress))
                            .rounded(radius::FULL)
                            .bg(colors.icon_base),
                    ),
            )
            .child(
                icon_button(
                    "transcribing-stop",
                    tr("Stop transcription"),
                    "SquareIcon",
                    window,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let note = this.note.clone();
                    transcriber(cx).update(cx, |transcriber, cx| transcriber.stop(&note, cx));
                })),
            )
    }

    fn render_fresh(&self, index: usize, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let colors = theme(window);
        let said = self.fresh.clone().unwrap_or_default();
        div()
            .debug_selector(|| "just-said".into())
            .w_full()
            .px_6()
            .flex()
            .justify_center()
            .when(index > 0 && !said.is_empty(), |view| view.pt_4())
            .child(
                div()
                    .w_full()
                    .max_w(note_width(cx))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_size(TEXT)
                    .line_height(gpui::relative(1.625))
                    .text_color(colors.text_muted)
                    .children(said),
            )
    }

    fn render_turn(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let colors = theme(window);
        let Some(turn) = self.transcript.turns.get(index) else {
            return self.render_fresh(index, window, cx).into_any_element();
        };
        let speaker = turn.speaker.clone();
        let named = turn.part.is_some();
        let chosen = self.chosen.has(turn);
        let text = self
            .editing
            .then(|| self.render_edit(index, window, cx))
            .flatten()
            .unwrap_or_else(|| self.render_words(index, window, cx).into_any_element());
        let dark = is_dark(window);
        div()
            .id(("turn", index))
            .debug_selector(|| format!("turn-{index}"))
            .w_full()
            .px_6()
            .flex()
            .justify_center()
            .when(index > 0, |view| view.pt_4())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu_at(index, event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.choose_turn(index, event.modifiers(), cx);
            }))
            .child(
                div().w_full().max_w(note_width(cx)).child(
                    div()
                        .px_2()
                        .mx(px(-9.))
                        .rounded(radius::LG)
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .when(chosen, |view| {
                            view.bg(colors.primary.opacity(0.1))
                                .border_color(colors.primary.opacity(0.3))
                        })
                        .children(speaker.map(|speaker| {
                            let label = speaker.name();
                            div()
                                .py_1()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(TEXT_XS)
                                .text_color(voice_color(speaker.hue, dark))
                                .when(self.picks_turns(Modifiers::default(), cx), |view| {
                                    view.child(round_check(chosen, colors))
                                })
                                .child(
                                    div()
                                        .id(("speaker", index))
                                        .debug_selector(|| format!("speaker-{index}"))
                                        .child(label.clone())
                                        .when(named, |view| {
                                            view.a11y_button(label)
                                                .cursor_pointer()
                                                .hover(|view| view.underline())
                                                .on_click(cx.listener(
                                                    move |this, event: &ClickEvent, window, cx| {
                                                        if this.picks_turns(event.modifiers(), cx) {
                                                            return;
                                                        }
                                                        cx.stop_propagation();
                                                        let position = event.position();
                                                        this.ask_who_spoke(
                                                            index, position, window, cx,
                                                        );
                                                    },
                                                ))
                                        }),
                                )
                        }))
                        .child(
                            div()
                                .text_size(TEXT)
                                .line_height(gpui::relative(1.625))
                                .child(text),
                        ),
                ),
            )
            .into_any_element()
    }
}

impl Render for MeetingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.wide != is_wide(cx) {
            self.wide = !self.wide;
            self.turns.remeasure();
        }
        self.layouts.clear();
        let chapters = self.render_moments(Moments::Chapters, window, cx);
        let marks = self.render_moments(Moments::Marks, window, cx);
        let chosen = self.render_chosen(window, cx);
        let player = self.player.clone();
        let progress = transcriber(cx).read(cx).progress(&self.note);
        let empty = self.transcript.turns.is_empty()
            && self.fresh.as_ref().is_none_or(|said| said.is_empty());
        let hindrance = recorder(cx)
            .read(cx)
            .hindrance()
            .filter(|_| self.fresh.is_some())
            .cloned();
        div()
            .id("meeting")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.held.is_some() && event.pressed_button == Some(MouseButton::Left) {
                    this.held = Some(this.part_at(event.position));
                    cx.notify();
                }
                this.drag(event, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .children(player.map(|player| {
                div()
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .px_6()
                    .pb_4()
                    .child(self.render_player(&player, window, cx))
            }))
            .children(progress.map(|progress| {
                div()
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .px_6()
                    .pb_4()
                    .child(self.render_progress(progress, window, cx))
            }))
            .children(hindrance.map(|text| {
                div()
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .px_6()
                    .pb_4()
                    .child(
                        div()
                            .id("hindrance")
                            .debug_selector(|| "hindrance".into())
                            .a11y_status(text.clone(), false)
                            .w_full()
                            .max_w(note_width(cx))
                            .text_size(TEXT)
                            .text_color(theme(window).text_muted)
                            .child(text),
                    )
            }))
            .children(chapters)
            .children(marks)
            .child(if empty && progress.is_some() {
                div().flex_1().into_any_element()
            } else if empty && self.fresh.is_some() {
                div()
                    .debug_selector(|| "listening".into())
                    .flex_1()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(empty_state(
                        "Mic01Icon",
                        tr("Listening..."),
                        Some(tr(
                            "Transcript will appear here when the first segment arrives.",
                        )),
                        window,
                    ))
                    .into_any_element()
            } else if empty {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(empty_state(
                        "Mic01Icon",
                        if self.player.is_some() {
                            tr("Audio available")
                        } else {
                            tr("No transcript available")
                        },
                        None,
                        window,
                    ))
                    .when(self.player.is_some(), |view| {
                        view.child(
                            div().mt(px(-40.)).flex().justify_center().child(
                                button("transcribe", tr("Transcribe"), "RotateCcwIcon", window)
                                    .debug_selector(|| "transcribe".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.transcribe(cx))),
                            ),
                        )
                    })
                    .into_any_element()
            } else {
                list(
                    self.turns.clone(),
                    cx.processor(|this, index, window, cx| this.render_turn(index, window, cx)),
                )
                .flex_1()
                .min_h_0()
                .pb_6()
                .into_any_element()
            })
            .children(chosen)
    }
}

/// The shape of a recording, up to where it was played in another color. `area`
/// gets the place where it is.
pub(super) fn wave(
    peaks: Option<AudioPeaks>,
    part: f32,
    area: Rc<Cell<Bounds<Pixels>>>,
    colors: Theme,
) -> gpui::Canvas<()> {
    canvas(
        move |bounds, _, _| area.set(bounds),
        move |bounds, _, window, _| {
            let Some(peaks) = peaks else {
                return;
            };
            let bars = bars(&peaks.channels, bounds.size.width / px(1.));
            let reached = bounds.left() + bounds.size.width * part;
            for (index, height) in bars.into_iter().enumerate() {
                let height = px((height * WAVE).max(2.));
                let origin = point(
                    bounds.left() + px(index as f32 * (BAR + GAP)),
                    bounds.center().y - height / 2.,
                );
                let color = if origin.x < reached {
                    colors.text_muted
                } else {
                    colors.layer_4
                };
                let bar = Bounds::new(origin, size(px(BAR), height));
                window.paint_quad(fill(bar, color).corner_radii(px(1.5)));
            }
            let line = Bounds::new(
                point(reached.min(bounds.right() - px(2.)), bounds.top()),
                size(px(2.), bounds.size.height),
            );
            window.paint_quad(fill(line, colors.icon_base));
        },
    )
}

/// A turn as it is copied.
fn written(turn: &Turn) -> String {
    match &turn.speaker {
        Some(speaker) => format!("{}: {}", speaker.name(), turn.text),
        None => turn.text.clone(),
    }
}

fn round_check(on: bool, colors: Theme) -> impl IntoElement {
    div()
        .size_4()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::FULL)
        .border_1()
        .border_color(if on {
            colors.primary
        } else {
            colors.border_strong
        })
        .when(on, |view| {
            view.bg(colors.primary)
                .child(icon("CheckIcon", px(10.), colors.primary_foreground))
        })
}

pub(super) fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// Offers the speeds of a player under its button.
pub(super) fn open_rates(
    player: &Entity<Player>,
    button: &Anchor,
    overlays: &Entity<Overlays>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let chosen = player.read(cx).rate();
    let items = RATES
        .into_iter()
        .map(|rate| {
            let player = player.downgrade();
            MenuItem::choice(rate_label(rate), rate == chosen, move |_, cx| {
                let _ = player.update(cx, |player, cx| player.set_rate(rate, cx));
            })
        })
        .collect();
    let position = button.below();
    overlays.update(cx, |overlays, cx| {
        overlays.open_menu(items, position, window, cx);
    });
}

/// How fast a player goes, to press for [`open_rates`].
pub(super) fn rate_button(
    rate: f32,
    anchor: &Anchor,
    window: &Window,
) -> gpui::Stateful<gpui::Div> {
    let colors = theme(window);
    div()
        .id("rate")
        .debug_selector(|| "rate".into())
        .a11y_button(tr("Playback speed"))
        .aria_value(rate_label(rate))
        .relative()
        .h_6()
        .px(px(6.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(radius::MD)
        .border_1()
        .border_color(colors.border_base)
        .font_family(MONO)
        .text_size(TEXT_XS)
        .text_color(colors.text_muted)
        .cursor_pointer()
        .hover(|view| view.bg(colors.overlay_hover))
        .child(rate_label(rate))
        .child(anchor.track())
}

fn rate_label(rate: f32) -> SharedString {
    format!("{rate}x").into()
}

/// How high each bar is, from 0 to 1, the loudest side of the call for each and
/// the loudest bar at the top.
fn bars(channels: &[Vec<f32>], width: f32) -> Vec<f32> {
    let count = ((width + GAP) / (BAR + GAP)).max(0.) as usize;
    let mut bars = vec![0_f32; count];
    for channel in channels {
        for (index, bar) in bars.iter_mut().enumerate() {
            let start = index * channel.len() / count;
            let end = ((index + 1) * channel.len() / count).max(start + 1);
            for peak in channel.get(start..end.min(channel.len())).unwrap_or(&[]) {
                *bar = bar.max(*peak);
            }
        }
    }
    let loudest = bars.iter().copied().fold(0., f32::max);
    if loudest > 0. {
        bars.iter_mut().for_each(|bar| *bar /= loudest);
    }
    bars
}

/// The color of a voice: OKLCH with the lightness and chroma of the current app.
fn voice_color(hue: f32, dark: bool) -> Hsla {
    let lightness: f32 = if dark { 0.72 } else { 0.55 };
    let (a, b) = (0.15 * hue.to_radians().cos(), 0.15 * hue.to_radians().sin());
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let channel = |linear: f32| {
        let linear = linear.clamp(0., 1.);
        if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1. / 2.4) - 0.055
        }
    };
    Rgba {
        r: channel(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        g: channel(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        b: channel(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        a: 1.,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_keep_the_loudest_side_and_fill_the_height() {
        let quiet = vec![0.1; 100];
        let mut other = vec![0.05; 100];
        other[99] = 0.5;
        let bars = bars(&[quiet, other], 48.);
        assert_eq!(bars.len(), 10);
        assert_eq!(bars[9], 1.);
        assert!((bars[0] - 0.2).abs() < 1e-6);
        assert!(super::bars(&[vec![0.; 10]], 0.).is_empty());
    }

    #[test]
    fn voices_have_the_colors_of_the_current_app() {
        // What chroma.oklch(0.72, 0.15, 10) gives there.
        let color = Rgba::from(voice_color(10., true));
        let bytes = [color.r, color.g, color.b].map(|part| (part * 255.).round() as u8);
        assert_eq!(bytes, [242, 121, 143]);
    }
}
