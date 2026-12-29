//! The floating bar: what is being recorded, over the other apps, with how to
//! stop it, and what was just said when the person rests the pointer on it or
//! pins it.

pub mod bar;
mod place;
mod window;

use std::time::Duration;

use anlg_transcript::ChannelProfile;
use futures::FutureExt as _;
use gpui::{App, AppContext as _, Context, Entity, Global, SharedString, Task, Window};

pub use place::{Placed, Shape};
pub use window::OnTop;

use crate::{
    i18n::tr,
    library::{Live, TRANSCRIPT_TABLES},
    main_window,
    preferences::preferences,
    recorder::{Phase, Recorder, recorder},
    store::{self, Transcript, Turn},
};

pub const SHOWN: &str = "show_floating_bar";
/// Not pinned. The name is from when the transcript was a window of its own.
const MINIMIZED: &str = "live_caption_minimized";
/// Long enough to cross the bar, or press a button, without opening it.
const OPENS_AFTER: Duration = Duration::from_millis(400);
/// Covers a slip off the edge.
const SHUTS_AFTER: Duration = Duration::from_millis(300);
const MOST_BUBBLES: usize = 200;
/// Shorter moments are not two people talking at once.
const OVERLAP: i64 = 300;

/// The window the bar is drawn in.
pub trait Place {
    /// Opens it, or gives it another shape. Says where it is.
    fn show(&mut self, floating: &Entity<Floating>, shape: Shape, cx: &mut App) -> Option<Placed>;
    fn close(&mut self, cx: &mut App);
    /// The pointer holds the handle, moves, and lets go.
    fn take(&mut self, window: &mut Window);
    fn drag(&mut self, window: &mut Window, cx: &mut App);
    fn let_go(&mut self, window: &mut Window);
}

/// What one person said, as the transcript over the bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub speaker: SharedString,
    pub is_self: bool,
    pub text: SharedString,
    pub start: i64,
    pub end: i64,
    /// Someone else spoke at the same time.
    pub overlaps: bool,
}

pub struct Floating {
    place: Option<Box<dyn Place>>,
    /// The note that is recorded.
    note: Option<String>,
    shown: bool,
    placed: Option<Placed>,
    transcript: Entity<Live<Transcript>>,
    /// Up to when the transcript has what was said.
    written_through: i64,
    bubbles: Vec<Bubble>,
    peeks: bool,
    /// Opening or shutting after a moment.
    peek: Option<(bool, Task<()>)>,
}

struct Installed(Entity<Floating>);

impl Global for Installed {}

pub fn floating(cx: &App) -> Option<Entity<Floating>> {
    Some(cx.try_global::<Installed>()?.0.clone())
}

/// Without a place nothing is drawn.
pub fn install(place: Option<Box<dyn Place>>, cx: &mut App) {
    let transcript = Live::new(
        TRANSCRIPT_TABLES,
        |_| async { Ok(Transcript::default()) }.boxed(),
        cx,
    );
    let floating = cx.new(|cx| {
        cx.observe(&recorder(cx), |this: &mut Floating, _, cx| this.look(cx))
            .detach();
        cx.observe(&preferences(cx), |this: &mut Floating, _, cx| this.look(cx))
            .detach();
        cx.observe(&transcript, |this: &mut Floating, _, cx| {
            this.written_through = recorder(cx).read(cx).saved_through();
            this.look(cx);
        })
        .detach();
        Floating {
            place,
            note: None,
            shown: false,
            placed: None,
            transcript,
            written_through: 0,
            bubbles: Vec::new(),
            peeks: false,
            peek: None,
        }
    });
    cx.set_global(Installed(floating));
}

impl Floating {
    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn placed(&self) -> Option<Placed> {
        self.placed
    }

    pub fn bubbles(&self) -> &[Bubble] {
        &self.bubbles
    }

    pub fn shape(&self, cx: &App) -> Shape {
        let pins = self.hears(cx);
        Shape {
            expanded: pins && (self.peeks || self.pinned(cx)),
            pins,
        }
    }

    pub fn pinned(&self, cx: &App) -> bool {
        !preferences(cx).read(cx).settings().is_on(MINIMIZED)
    }

    fn hears(&self, cx: &App) -> bool {
        let recorder = recorder(cx).read(cx);
        recorder.note().is_some_and(|note| recorder.hears(note))
    }

    pub fn pin(&mut self, pinned: bool, cx: &mut Context<Self>) {
        if !pinned {
            self.peeks = false;
        }
        self.peek = None;
        set(MINIMIZED, !pinned, cx);
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        set(SHOWN, false, cx);
    }

    /// The pointer is over the bar, or left it.
    pub fn hover(&mut self, over: bool, cx: &mut Context<Self>) {
        if self.peek.as_ref().is_some_and(|(open, _)| *open == over) {
            return;
        }
        self.peek = None;
        if self.peeks == over {
            return;
        }
        let after = if over { OPENS_AFTER } else { SHUTS_AFTER };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |this, cx| {
                this.peeks = over && this.hears(cx);
                // Kept until here, for this runs in it.
                let over = this.peek.take();
                cx.defer(|_| drop(over));
                this.look(cx);
            });
        });
        self.peek = Some((over, task));
    }

    pub fn take(&mut self, window: &mut Window) {
        self.peek = None;
        if let Some(place) = &mut self.place {
            place.take(window);
        }
    }

    pub fn drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = &mut self.place {
            place.drag(window, cx);
        }
    }

    pub fn let_go(&mut self, window: &mut Window) {
        if let Some(place) = &mut self.place {
            place.let_go(window);
        }
    }

    /// The recorder tells of itself twice a second, so this also follows the
    /// window that is in front.
    fn look(&mut self, cx: &mut Context<Self>) {
        let of = recorder(cx);
        let recording = of.read(cx).phase() == Phase::Recording;
        let note = of.read(cx).note().filter(|_| recording).map(str::to_owned);
        if note != self.note {
            self.note = note.clone();
            self.written_through = 0;
            self.peeks = false;
            self.peek = None;
            self.transcript.update(cx, |live, cx| {
                live.read_with(
                    move |db| {
                        let note = note.clone();
                        async move {
                            match note {
                                Some(note) => store::load_transcript(&db, &note, false, "").await,
                                None => Ok(Transcript::default()),
                            }
                        }
                        .boxed()
                    },
                    cx,
                );
            });
            if self.note.is_some() && self.pinned(cx) {
                // Each meeting starts with the transcript shut.
                set(MINIMIZED, true, cx);
            }
        }
        let transcript = self.transcript.read(cx).value();
        self.bubbles = bubbles(&transcript.turns, of.read(cx), self.written_through);
        let wanted = preferences(cx).read(cx).settings().is_on(SHOWN);
        let this = cx.entity();
        // The window may be the one that is asked.
        cx.defer(move |cx| {
            let away = main_window::is_away(cx);
            this.update(cx, |this, cx| {
                this.show(this.note.is_some() && wanted && away, cx);
            });
        });
        cx.notify();
    }

    fn show(&mut self, wanted: bool, cx: &mut Context<Self>) {
        if !wanted {
            if std::mem::take(&mut self.shown) {
                self.peeks = false;
                self.peek = None;
                if let Some(place) = &mut self.place {
                    place.close(cx);
                }
                cx.notify();
            }
            return;
        }
        self.shown = true;
        let shape = self.shape(cx);
        let this = cx.entity();
        // Opening the window draws it, which reads this.
        cx.defer(move |cx| {
            let place = this.update(cx, |this, _| this.shown.then(|| this.place.take())?);
            let Some(mut place) = place else {
                return;
            };
            let placed = place.show(&this, shape, cx);
            this.update(cx, |this, cx| {
                this.place = Some(place);
                if !this.shown
                    && let Some(place) = &mut this.place
                {
                    place.close(cx);
                }
                if this.placed != placed {
                    this.placed = placed;
                    cx.notify();
                }
            });
        });
    }
}

fn set(key: &str, on: bool, cx: &mut App) {
    preferences(cx).update(cx, |it, cx| it.set([(key, on.into())], cx));
}

/// Shows the bar or takes it away, from the menu of the note or the palette.
pub fn toggle(cx: &mut App) {
    let on = preferences(cx).read(cx).settings().is_on(SHOWN);
    set(SHOWN, !on, cx);
}

/// The turns that are stored, and what was said after them.
fn bubbles(turns: &[Turn], recorder: &Recorder, through: i64) -> Vec<Bubble> {
    let stored = turns.iter().filter_map(|turn| {
        let speaker = turn.speaker.as_ref()?;
        // Until somebody says whose voice it is, the microphone's is the person's.
        let key = turn.part.as_ref().map(|part| &part.key);
        let unnamed = key.is_some_and(|key| {
            key.channel == ChannelProfile::DirectMic && key.speaker_human_id.is_none()
        });
        let is_self = speaker.is_self || unnamed;
        Some(Bubble {
            speaker: if is_self { tr("You") } else { speaker.name() },
            is_self,
            text: turn.text.trim().to_owned().into(),
            start: turn.words.first()?.start,
            end: turn.words.last()?.end,
            overlaps: false,
        })
    });
    let fresh = recorder.sides_said(through).into_iter().map(|said| Bubble {
        speaker: if said.side == 0 {
            tr("You")
        } else {
            tr("Speaker")
        },
        is_self: said.side == 0,
        text: said.text.into(),
        start: said.start,
        end: said.end,
        overlaps: false,
    });
    let mut bubbles: Vec<Bubble> = stored
        .chain(fresh)
        .filter(|bubble| !bubble.text.is_empty())
        .collect();
    let extra = bubbles.len().saturating_sub(MOST_BUBBLES);
    bubbles.drain(..extra);
    mark_overlaps(&mut bubbles);
    bubbles
}

fn mark_overlaps(bubbles: &mut [Bubble]) {
    for at in 1..bubbles.len() {
        let (before, now) = bubbles.split_at_mut(at);
        let now = &mut now[0];
        for other in before {
            let another = other.is_self != now.is_self || other.speaker != now.speaker;
            if another && other.end.min(now.end) - other.start.max(now.start) >= OVERLAP {
                other.overlaps = true;
                now.overlaps = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_people_at_once_are_marked() {
        let bubble = |speaker: &'static str, start, end| Bubble {
            speaker: speaker.into(),
            is_self: speaker == "You",
            text: "a".into(),
            start,
            end,
            overlaps: false,
        };
        let mut said = [
            bubble("You", 0, 1000),
            bubble("Ana", 900, 2000),
            bubble("You", 1500, 2500),
            bubble("You", 2000, 3000),
        ];
        mark_overlaps(&mut said);
        assert_eq!(said.map(|it| it.overlaps), [false, true, true, false]);
    }
}
