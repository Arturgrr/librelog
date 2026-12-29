//! The editor of a recording, in a window of its own: what stays of it, the
//! zooms, what is around it and the export, which the engine of the captures
//! writes. Only offered where it can (see `Outside::edits_videos`).

mod export;
mod layout;
mod panels;
mod preview;
mod state;
#[cfg(test)]
mod tests;
mod timeline;
mod tracks;

use std::{cell::Cell, path::Path, rc::Rc, sync::Arc, time::Duration};

use anlg_capture_editor::{Backdrop, Color};
use anlg_capture_engine::{self as engine, VideoEdit, VideoProject};
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, Role, SharedString, Subscription, Task, TitlebarOptions,
    Window, WindowBounds, WindowHandle, WindowOptions, canvas, div, prelude::*, px, size,
};

use self::{
    export::Export,
    layout::{Size, edited_duration, playable},
    preview::Gradient,
    state::{Selection, State},
    timeline::Grab,
    tracks::{SoundTrack, volume_of},
};
use super::{
    capture_editor::{
        controls::IconButton,
        panel::{BackdropEvent, BackdropPanel},
    },
    overlays::Overlays,
};
use crate::{
    capture::{CaptureEntry, captures},
    i18n::tr,
    identity::APP_ID,
    sharing,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, text_button},
        controls::SliderState,
        pictures::Pictures,
        theme::{MONO, SANS, theme},
        tooltip::shortcut,
    },
    video::{Options, Video, VideoEvent},
};

const SAVE_AFTER: Duration = Duration::from_millis(600);
/// Further than this from the picture, a track is put back with it.
const DRIFT: Duration = Duration::from_millis(120);
/// The longest side of what the preview decodes, in pixels.
const LARGEST: u32 = 1920;
const LARGEST_CAMERA: u32 = 1080;
const SIDE: f32 = 320.;
const BAR: f32 = 44.;

/// Opens a recording in a window of its own.
pub fn open_video_window(
    entry: &CaptureEntry,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<VideoWindow>> {
    let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
    let title = Path::new(&entry.path).file_name().unwrap_or_default();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(960.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.to_string_lossy().into_owned().into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    // The one who opens it may be the captures, which can't be asked meanwhile.
    let id = entry.id.clone();
    cx.open_window(options, |window, cx| {
        sharing::follow(window, cx);
        cx.new(|cx| VideoWindow::new(id, window, cx))
    })
}

/// The window: empty while the recording is read, then its editor.
pub struct VideoWindow {
    content: Content,
    focus: FocusHandle,
}

enum Content {
    Loading,
    Failed(SharedString),
    Editor(Entity<VideoEditor>),
}

impl VideoWindow {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| this.keep(cx));
            true
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(project) = cx.update(|_, cx| {
                let captures = captures(cx);
                captures.read(cx).video_project(id, cx)
            }) else {
                return;
            };
            let project = project.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.content = match project {
                    Ok(project) => {
                        Content::Editor(cx.new(|cx| VideoEditor::new(project, window, cx)))
                    }
                    Err(why) => Content::Failed(why),
                };
                cx.notify();
            });
        })
        .detach();
        Self {
            content: Content::Loading,
            focus,
        }
    }

    /// `None` until the recording is read.
    pub fn editor(&self) -> Option<&Entity<VideoEditor>> {
        match &self.content {
            Content::Editor(editor) => Some(editor),
            _ => None,
        }
    }

    /// Saves what was changed a moment ago.
    fn keep(&self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            editor.update(cx, |editor, cx| editor.save(cx)).detach();
        }
    }
}

impl Render for VideoWindow {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        div()
            .size_full()
            .bg(colors.background)
            .text_color(colors.foreground)
            .font_family(SANS)
            .text_size(TEXT)
            .line_height(px(20.))
            .map(|view| match &self.content {
                Content::Editor(editor) => view.child(editor.clone()),
                Content::Loading | Content::Failed(_) => {
                    view.track_focus(&self.focus)
                        .on_key_down(|event: &KeyDownEvent, window, _| {
                            if event.keystroke.key == "escape" || closes(event) {
                                window.remove_window();
                            }
                        })
                }
            })
            .when_some(
                match &self.content {
                    Content::Failed(why) => Some(why.clone()),
                    _ => None,
                },
                |view, why| {
                    view.flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_4()
                        .p_8()
                        .child(
                            div()
                                .id("capture-failed")
                                .debug_selector(|| "capture-failed".into())
                                .a11y_status(why.clone(), true)
                                .child(why),
                        )
                        .child(
                            text_button("capture-close", tr("Close"), window)
                                .on_click(|_, window, _| window.remove_window()),
                        )
                },
            )
    }
}

fn closes(event: &KeyDownEvent) -> bool {
    let held = event.keystroke.modifiers;
    event.keystroke.key == "w" && (held.control || held.platform)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Background,
    Zoom,
    Tracks,
    Export,
}

/// What plays along with the picture: the camera, or a sound kept apart.
struct Follower {
    video: Entity<Video>,
    sound: Option<SoundTrack>,
    /// Where it was put while the picture was stopped.
    put: Option<Duration>,
    _changes: Subscription,
}

#[derive(Default)]
struct Sliders {
    zoom: SliderState,
    sounds: [SliderState; 2],
    camera: SliderState,
}

pub struct VideoEditor {
    state: State,
    video: Entity<Video>,
    /// Its own sound, unless that comes from the followers.
    heard: bool,
    camera: Option<Entity<Video>>,
    followers: Vec<Follower>,
    playing: bool,
    broken: bool,
    tab: Tab,
    panel: Entity<BackdropPanel>,
    overlays: Entity<Overlays>,
    sliders: Sliders,
    export: Export,
    grab: Option<Grab>,
    tracks: Rc<Cell<Bounds<Pixels>>>,
    frame: Rc<Cell<Bounds<Pixels>>>,
    gradient: Option<Gradient>,
    backdrops: Entity<Pictures>,
    saved: Arc<VideoEdit>,
    /// The edit that is saved in a moment.
    waiting: Option<(Arc<VideoEdit>, Task<()>)>,
    save_error: Option<SharedString>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 7],
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.
}

fn duration(ms: f64) -> Duration {
    Duration::try_from_secs_f64(ms / 1000.).unwrap_or_default()
}

/// The same background as the editor of pictures has it.
fn drawn(backdrop: &engine::Backdrop) -> Backdrop {
    Backdrop {
        colors: backdrop
            .colors
            .iter()
            .filter_map(|color| Color::parse(color))
            .collect(),
        angle: backdrop.angle,
        image: backdrop.image.clone(),
        padding: backdrop.padding,
        radius: backdrop.radius,
        shadow: backdrop.shadow,
    }
}

fn kept(backdrop: &Backdrop) -> engine::Backdrop {
    engine::Backdrop {
        colors: backdrop.colors.iter().map(Color::to_string).collect(),
        angle: backdrop.angle,
        image: backdrop.image.clone(),
        padding: backdrop.padding,
        radius: backdrop.radius,
        shadow: backdrop.shadow,
    }
}

impl VideoEditor {
    fn new(project: VideoProject, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let parts = project.parts.clone();
        let movie = project.entry.path.clone();
        // With the camera apart, the picture without it is under it.
        let apart = parts.screen.clone().zip(parts.camera.clone());
        let sounds: Vec<(SoundTrack, String)> = match (parts.microphone, parts.system) {
            (Some(microphone), Some(system)) => vec![
                (SoundTrack::Microphone, microphone),
                (SoundTrack::System, system),
            ],
            _ if apart.is_some() => vec![(SoundTrack::Sound, movie.clone())],
            _ => Vec::new(),
        };
        let heard = sounds.is_empty();
        let (screen, camera) = match apart {
            Some((screen, camera)) => (screen, Some(camera)),
            None => (movie, None),
        };
        let open = |path: &str, largest, sound, cx: &mut Context<Self>| {
            cx.new(|cx| Video::new(Path::new(path), Options { largest, sound }, cx))
        };
        let video = open(&screen, Some(LARGEST), heard, cx);
        let camera = camera.map(|path| {
            let camera = open(&path, Some(LARGEST_CAMERA), false, cx);
            // As the bubble was on the screen.
            camera.update(cx, |camera, _| camera.mirror());
            camera
        });
        let mut followers = Vec::new();
        let mut follow = |video: Entity<Video>, sound, cx: &mut Context<Self>| {
            followers.push(Follower {
                _changes: cx.observe(&video, |this, _, cx| {
                    this.gather(cx);
                    cx.notify();
                }),
                video,
                sound,
                put: None,
            });
        };
        if let Some(camera) = &camera {
            follow(camera.clone(), None, cx);
        }
        for (track, path) in sounds {
            let sound = open(&path, None, true, cx);
            follow(sound, Some(track), cx);
        }
        let overlays = cx.new(|_| Overlays::default());
        let panel = cx.new(|cx| BackdropPanel::new(overlays.clone(), focus.clone(), cx));
        let backdrops = cx.new(|_| Pictures::new(LARGEST));
        let subscriptions = [
            cx.observe(&video, |this, _, cx| this.follow(cx)),
            cx.subscribe(&video, |this, _, VideoEvent::Failed(_), cx| {
                this.playing = false;
                this.broken = true;
                cx.notify();
            }),
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.subscribe(&panel, Self::set_backdrop),
            cx.observe(&backdrops, |_, _, cx| cx.notify()),
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
            cx.on_app_quit(|this, cx| {
                let saved = this.save(cx);
                async move {
                    let _ = saved.await;
                }
            }),
        ];
        let export = Export::new(captures(cx).read(cx).choices());
        let state = State::new(project);
        Self {
            saved: state.kept().clone(),
            state,
            video,
            heard,
            camera,
            followers,
            playing: false,
            broken: false,
            tab: Tab::Background,
            panel,
            overlays,
            sliders: Sliders::default(),
            export,
            grab: None,
            tracks: Rc::default(),
            frame: Rc::default(),
            gradient: None,
            backdrops,
            waiting: None,
            save_error: None,
            focus,
            _subscriptions: subscriptions,
        }
    }

    /// Changes the edit, or what is chosen of it.
    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut State)) {
        let chosen = self.state.selected_zoom().is_some();
        change(&mut self.state);
        // Choosing a zoom opens its settings.
        if !chosen && self.state.selected_zoom().is_some() {
            self.tab = Tab::Zoom;
        }
        let kept = self.state.kept();
        let waits = self.waiting.as_ref().map(|(edit, _)| edit);
        if !Arc::ptr_eq(kept, waits.unwrap_or(&self.saved)) {
            let wait = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAVE_AFTER).await;
                let _ = this.update(cx, |this, cx| this.save(cx).detach());
            });
            self.waiting = Some((kept.clone(), wait));
        }
        self.gather(cx);
        cx.notify();
    }

    /// Saves now what waits to be.
    fn save(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let Some((edit, wait)) = self.waiting.take() else {
            return Task::ready(true);
        };
        // It may be what called.
        wait.detach();
        self.saved = edit.clone();
        let id = self.state.project.entry.id.clone();
        let captures = captures(cx);
        let saved = captures.read(cx).save_video_edit(id, (*edit).clone(), cx);
        cx.spawn(async move |this, cx| {
            let error = saved.await.err();
            let done = error.is_none();
            let _ = this.update(cx, |this, cx| {
                this.save_error = error;
                cx.notify();
            });
            done
        })
    }

    fn set_backdrop(
        &mut self,
        _: Entity<BackdropPanel>,
        event: &BackdropEvent,
        cx: &mut Context<Self>,
    ) {
        self.change(cx, |state| match event {
            BackdropEvent::Backdrop(backdrop) => {
                state.preview(|edit| edit.backdrop = kept(backdrop));
            }
            BackdropEvent::Aspect(aspect) => state.preview(|edit| edit.aspect = aspect.clone()),
            BackdropEvent::Settled => state.settle(),
            BackdropEvent::Unreadable => {}
        });
        if matches!(event, BackdropEvent::Unreadable) {
            self.overlays.update(cx, |overlays, cx| {
                overlays.say_failed(tr("Something went wrong"), cx);
            });
        }
    }

    /// The picture moved on: past what was cut, if it plays.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let video = self.video.read(cx);
        let at = milliseconds(video.position());
        let (length, ended, seeking) = (video.duration(), video.ended(), video.is_seeking());
        let ready = video.is_ready();
        if ready && !self.state.is_loaded() {
            let (width, height) = video.size().unwrap_or((16, 9));
            self.state
                .load(milliseconds(length), Size::new(width.into(), height.into()));
        }
        if self.playing && !seeking {
            let next = playable(&self.state.edit().clips, at).filter(|_| !ended);
            match next {
                Some(next) => {
                    if next > at + 1. {
                        self.video
                            .update(cx, |video, cx| video.seek(duration(next), cx));
                    }
                    self.state.time = next;
                }
                None => {
                    self.pause(cx);
                    self.state.time = at;
                }
            }
        }
        self.gather(cx);
        cx.notify();
    }

    /// Puts the camera and the sounds where the picture is, as loud as the edit
    /// says.
    fn gather(&mut self, cx: &mut Context<Self>) {
        let edit = self.state.edit().clone();
        if self.heard {
            let volume = volume_of(&edit, SoundTrack::Sound);
            self.video
                .update(cx, |video, cx| video.set_volume(volume, cx));
        }
        let at = self.video.read(cx).position();
        let playing = self.playing;
        for follower in &mut self.followers {
            let Follower {
                video, sound, put, ..
            } = follower;
            video.update(cx, |video, cx| {
                if let Some(track) = sound {
                    video.set_volume(volume_of(&edit, *track), cx);
                }
                if !playing {
                    video.pause(cx);
                }
                if !video.is_ready() || video.is_seeking() {
                    return;
                }
                if !playing {
                    if *put != Some(at) {
                        *put = Some(at);
                        video.seek(at, cx);
                    }
                    return;
                }
                *put = None;
                if at < video.duration() && video.position().abs_diff(at) > DRIFT {
                    video.seek(at, cx);
                }
                if !video.ended() {
                    video.play(cx);
                }
            });
        }
    }

    fn seek(&mut self, ms: f64, cx: &mut Context<Self>) {
        self.state.time = ms;
        self.video
            .update(cx, |video, cx| video.seek(duration(ms), cx));
        self.gather(cx);
        cx.notify();
    }

    fn pause(&mut self, cx: &mut Context<Self>) {
        self.playing = false;
        self.video.update(cx, Video::pause);
        self.gather(cx);
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.playing {
            self.pause(cx);
            return;
        }
        if self.broken {
            return;
        }
        let clips = &self.state.edit().clips;
        let at = milliseconds(self.video.read(cx).position());
        let first = clips.first().map_or(0., |clip| clip.start_ms);
        let from = playable(clips, at + 1.).unwrap_or(first);
        // Close enough stays put: a seek would drop the frame it is on.
        if (from - at).abs() > 5. {
            self.seek(from, cx);
        }
        self.playing = true;
        self.video.update(cx, Video::play);
        self.gather(cx);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        let on_control = !self.focus.is_focused(window);
        if closes(event) {
            self.save(cx).detach();
            window.remove_window();
            return;
        }
        if held.control || held.platform {
            match (key, held.shift) {
                ("z", false) => self.change(cx, State::undo),
                ("z", true) | ("y", _) => self.change(cx, State::redo),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        if held.alt {
            return;
        }
        match key {
            "tab" if held.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            "s" => self.change(cx, State::cut),
            "z" => self.change(cx, State::zoom_here),
            "delete" | "backspace" => self.change(cx, State::remove),
            "escape" if self.state.selection.is_some() => {
                self.change(cx, |state| state.selection = None);
            }
            "escape" if on_control => window.focus(&self.focus, cx),
            "space" if !on_control => self.toggle(cx),
            "left" | "right" if !on_control => {
                let step = if held.shift { 1000. } else { 1000. / 30. };
                let by = if key == "left" { -step } else { step };
                let to = (self.state.time + by).min(self.state.duration()).max(0.);
                self.pause(cx);
                self.seek(to, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Follows the pointer wherever it goes while it holds something.
    fn hold(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let moved = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    moved.update(cx, |this, cx| {
                        if this.grab.is_none() {
                            return;
                        }
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag(event.position, cx);
                        } else {
                            this.let_go(cx);
                        }
                    });
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        entity.update(cx, |this, cx| this.let_go(cx));
                    }
                });
            },
        )
        .absolute()
    }

    fn drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        match self.grab.clone() {
            None => {}
            Some(Grab::Scrub) => self.seek(self.time_at(at.x), cx),
            Some(Grab::Span {
                base,
                which,
                part,
                from,
            }) => {
                let by = self.time_at(at.x) - from;
                self.change(cx, |state| state.drag(&base, which, part, by));
            }
            Some(Grab::Aim) => self.aim(at, cx),
            Some(Grab::Camera {
                place,
                from,
                resizes,
            }) => self.move_camera(place, at - from, resizes, cx),
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.grab.take().is_some() {
            self.change(cx, State::settle);
        }
    }

    fn select(&mut self, which: Option<Selection>, cx: &mut Context<Self>) {
        self.change(cx, |state| state.selection = which);
    }

    fn render_controls(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let state = &self.state;
        let edit = state.edit();
        type Run = fn(&mut VideoEditor, &mut Context<VideoEditor>);
        let press = |button: IconButton, run: Run| {
            let enabled = button.enabled;
            button.build(window).when(enabled, |view| {
                view.on_click(cx.listener(move |this, _, _, cx| run(this, cx)))
            })
        };
        let (play, sign) = if self.playing {
            (tr("Pause"), "PauseIcon")
        } else {
            (tr("Play"), "PlayIcon")
        };
        let (sound, speaker) = if edit.muted {
            (tr("Turn the sound on"), "VolumeXIcon")
        } else {
            (tr("Turn the sound off"), "VolumeHighIcon")
        };
        let time = format!(
            "{} / {}",
            timeline::clock(state.edited_time()),
            timeline::clock(edited_duration(&edit.clips))
        );
        div()
            .id("video-playback")
            .a11y_group(Role::Toolbar, tr("Playback"))
            .h(px(BAR))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px_3()
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.layer_1)
            .child(press(
                IconButton::new("undo", tr("Undo"), "EditorUndoIcon")
                    .keys(shortcut("Z", false))
                    .enabled(state.can_undo()),
                |this, cx| this.change(cx, State::undo),
            ))
            .child(press(
                IconButton::new("redo", tr("Redo"), "EditorRedoIcon")
                    .keys(shortcut("Z", true))
                    .enabled(state.can_redo()),
                |this, cx| this.change(cx, State::redo),
            ))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(press(
                        IconButton::new("play", play, sign)
                            .keys(tr("Space"))
                            .enabled(!self.broken),
                        Self::toggle,
                    ))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(TEXT_XS)
                            .text_color(colors.muted_foreground)
                            .child(time),
                    ),
            )
            .child(press(
                IconButton::new("sound", sound, speaker),
                |this, cx| {
                    this.change(cx, |state| state.apply(|edit| edit.muted = !edit.muted));
                },
            ))
            .child(press(
                IconButton::new("split", tr("Split here"), "ScissorIcon")
                    .keys("S".into())
                    .enabled(state.can_cut()),
                |this, cx| this.change(cx, State::cut),
            ))
            .child(press(
                IconButton::new("zoom-here", tr("Zoom here"), "ZoomInIcon")
                    .keys("Z".into())
                    .enabled(state.can_zoom_here()),
                |this, cx| this.change(cx, State::zoom_here),
            ))
            .child(press(
                IconButton::new("remove", tr("Delete what is selected"), "TrashIcon")
                    .keys("⌫".into())
                    .enabled(state.can_remove()),
                |this, cx| this.change(cx, State::remove),
            ))
    }
}

impl Render for VideoEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let area = window.viewport_size();
        let room = Size::new(
            f64::from(area.width - px(SIDE)).max(1.),
            f64::from(area.height - px(BAR + timeline::HEIGHT)).max(1.),
        );
        let main = div()
            .id("video-editor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .child(self.hold(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(self.render_preview(room, window, cx))
                            .child(self.render_controls(window, cx)),
                    )
                    .child(self.render_side(window, cx)),
            )
            .child(self.render_timeline(window, cx));
        // Beside the editor, so that what is typed in a list is no shortcut.
        div()
            .size_full()
            .relative()
            .child(main)
            .child(self.overlays.clone())
    }
}
