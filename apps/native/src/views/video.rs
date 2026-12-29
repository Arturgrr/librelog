//! A video with its controls over it.

use std::{path::Path, time::Duration};

use gpui::{
    AnyElement, Bounds, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, MouseButton,
    Pixels, Render, Role, SharedString, Stateful, Subscription, Task, Window, canvas, div, point,
    prelude::*, px, size,
};

use crate::{
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon},
        controls::{Scale, SliderState, toned_slider},
        theme::{MONO, radius},
    },
    video::{Options, Problem, Video, VideoEvent},
};

/// How long the controls stay after the pointer rests, while it plays.
const REST: Duration = Duration::from_millis(2500);
/// What an arrow key jumps, and what it turns the sound up by.
const JUMP: Duration = Duration::from_secs(5);
const LOUDER: f64 = 0.1;

pub enum PaneEvent {
    /// It can't be played here: what to tell once it opened elsewhere.
    Failed(SharedString),
}

pub struct VideoPane {
    video: Entity<Video>,
    label: SharedString,
    focus: FocusHandle,
    /// The pointer moved over it a moment ago.
    awake: bool,
    resting: Task<()>,
    place: SliderState,
    volume: SliderState,
    _video: [Subscription; 2],
}

impl EventEmitter<PaneEvent> for VideoPane {}

/// What is told when a video is opened in the player of the system instead.
fn elsewhere(problem: &Problem) -> SharedString {
    match problem {
        Problem::Lacking(_) if cfg!(target_os = "linux") => tr(
            "This computer can't decode the video, so it opened in your video player. To play videos here, install GStreamer and its H.264 decoder.",
        ),
        Problem::Lacking(_) | Problem::Broken(_) => {
            tr("The video can't be played here, so it opened in your video player.")
        }
    }
}

impl VideoPane {
    /// Plays it right away. `largest` is the longest side it is shown with, in
    /// pixels.
    pub fn new(
        path: &Path,
        label: SharedString,
        largest: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let options = Options {
            largest: Some(largest),
            sound: true,
        };
        let video = cx.new(|cx| {
            let mut video = Video::new(path, options, cx);
            video.play(cx);
            video
        });
        let focus = cx.focus_handle().tab_stop(true);
        focus.focus(window, cx);
        let subscriptions = [
            cx.observe(&video, |_, _, cx| cx.notify()),
            cx.subscribe(&video, |_, _, event, cx| match event {
                VideoEvent::Failed(problem) => cx.emit(PaneEvent::Failed(elsewhere(problem))),
            }),
        ];
        let mut this = Self {
            video,
            label,
            focus,
            awake: false,
            resting: Task::ready(()),
            place: SliderState::default(),
            volume: SliderState::default(),
            _video: subscriptions,
        };
        this.wake(cx);
        this
    }

    /// Its width by its height, once it is known.
    pub fn shape(&self, cx: &gpui::App) -> Option<f32> {
        let (width, height) = self.video.read(cx).size()?;
        Some(width as f32 / height as f32)
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.awake {
            self.awake = true;
            cx.notify();
        }
        self.resting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                this.awake = false;
                cx.notify();
            });
        });
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let known = [
            "space", "k", "left", "right", "home", "end", "up", "down", "m",
        ];
        if event.keystroke.modifiers.modified() || !known.contains(&key) {
            return;
        }
        self.video.update(cx, |video, cx| {
            let (position, volume) = (video.position(), video.volume());
            match key {
                "left" => video.seek(position.saturating_sub(JUMP), cx),
                "right" => video.seek(position + JUMP, cx),
                "home" => video.seek(Duration::ZERO, cx),
                "end" => video.seek(video.duration(), cx),
                "up" => video.set_volume(volume + LOUDER, cx),
                "down" => video.set_volume(volume - LOUDER, cx),
                "m" => video.toggle_mute(cx),
                _ => video.toggle(cx),
            }
        });
        self.wake(cx);
        cx.stop_propagation();
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let video = self.video.read(cx);
        let (position, length) = (video.position(), video.duration());
        let volume = video.volume();
        let (sign, action) = if video.plays() {
            ("PauseIcon", tr("Pause"))
        } else {
            ("PlayIcon", tr("Play"))
        };
        let (speaker, sound) = if volume == 0. {
            ("VolumeXIcon", tr("Unmute"))
        } else {
            ("VolumeHighIcon", tr("Mute"))
        };
        let tones = (gpui::white().opacity(0.35), gpui::white());
        let total = length.as_secs_f64().max(0.01);
        let (moved, louder) = (self.video.clone(), self.video.clone());
        let place = toned_slider(
            "video-place",
            tr("Playback"),
            position.as_secs_f64(),
            Scale {
                min: 0.,
                max: total,
                step: total / 1000.,
            },
            self.place.clone(),
            move |at, _, cx| {
                let at = Duration::try_from_secs_f64(at).unwrap_or_default();
                moved.update(cx, |video, cx| video.seek(at, cx));
            },
            tones,
        );
        let volume = toned_slider(
            "video-volume",
            tr("Volume"),
            volume,
            Scale {
                min: 0.,
                max: 1.,
                step: 0.05,
            },
            self.volume.clone(),
            move |volume, _, cx| louder.update(cx, |video, cx| video.set_volume(volume, cx)),
            tones,
        );
        div()
            .id("video-controls")
            .debug_selector(|| "video-controls".into())
            .a11y_group(Role::Toolbar, tr("Playback"))
            .absolute()
            .left_2()
            .right_2()
            .bottom_2()
            .h_8()
            .px_1()
            .flex()
            .items_center()
            .gap_1()
            .rounded(radius::MD)
            .bg(gpui::black().opacity(0.65))
            .text_color(gpui::white())
            .occlude()
            .cursor_default()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                control("video-play", action, sign).on_click(cx.listener(|this, _, _, cx| {
                    this.video.update(cx, Video::toggle);
                })),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_1()
                    .font_family(MONO)
                    .text_size(TEXT_XS)
                    .child(format!("{} / {}", clock(position), clock(length))),
            )
            .child(place)
            .child(
                control("video-mute", sound, speaker).on_click(cx.listener(|this, _, _, cx| {
                    this.video.update(cx, Video::toggle_mute);
                })),
            )
            .child(div().flex().w_16().flex_shrink_0().pr_2().child(volume))
    }
}

fn control(id: &'static str, label: SharedString, sign: &'static str) -> Stateful<gpui::Div> {
    div()
        .debug_selector(|| id.into())
        .id(id)
        .a11y_button(label)
        .size_7()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::SM)
        .cursor_pointer()
        .hover(|view| view.bg(gpui::white().opacity(0.15)))
        .child(icon(sign, px(16.), gpui::white()))
}

pub fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The largest place of this shape in the middle of `bounds`.
pub fn contain(bounds: Bounds<Pixels>, shape: f32) -> Bounds<Pixels> {
    let width = bounds.size.width.min(bounds.size.height * shape);
    let fitted = size(width, width / shape.max(0.001));
    let origin = bounds.origin
        + point(
            (bounds.size.width - fitted.width) / 2.,
            (bounds.size.height - fitted.height) / 2.,
        );
    Bounds::new(origin, fitted)
}

/// The smallest place of this shape that covers `bounds`, from its middle.
pub fn cover(bounds: Bounds<Pixels>, shape: f32) -> Bounds<Pixels> {
    let width = bounds.size.width.max(bounds.size.height * shape);
    let grown = size(width, width / shape.max(0.001));
    let origin = bounds.origin
        + point(
            (bounds.size.width - grown.width) / 2.,
            (bounds.size.height - grown.height) / 2.,
        );
    Bounds::new(origin, grown)
}

/// A video that fills its place, as far as its shape lets it.
pub fn screen(video: &Entity<Video>, cx: &mut gpui::App) -> AnyElement {
    let pictures = video.update(cx, |video, _| video.pictures());
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let place = contain(bounds, pictures.shape().unwrap_or(1.));
            pictures.paint(place, place, px(0.), window);
        },
    )
    .size_full()
    .into_any_element()
}

impl Render for VideoPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.awake || !self.video.read(cx).plays() || {
            self.focus.is_focused(window) && window.last_input_was_keyboard()
        };
        let screen = screen(&self.video, cx);
        div()
            .id("video")
            .debug_selector(|| "video".into())
            .a11y_group(Role::Video, self.label.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_move(cx.listener(|this, _, _, cx| this.wake(cx)))
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.video.update(cx, Video::toggle);
            }))
            .child(screen)
            .when(shown, |view| view.child(self.render_bar(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_has_hours_only_when_there_are() {
        let told = [0, 9, 75, 3600 + 62].map(|at| clock(Duration::from_secs(at)));
        assert_eq!(told, ["0:00", "0:09", "1:15", "1:01:02"]);
    }
}
