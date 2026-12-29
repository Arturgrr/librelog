//! The editor of a captured picture, in a window of its own. The rules and the
//! drawing are `anlg_capture_editor`'s; what is done with the edited picture is
//! the caller's.

mod canvas;
mod color_picker;
pub(super) mod controls;
pub(super) mod panel;
mod picture;
#[cfg(test)]
mod tests;
mod toolbar;

use std::{path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use anlg_capture_editor::{
    Action, Editor, Job, Key, Modifiers, Point, Renderer, Request, Stage, to_png,
};
use futures::channel::oneshot;
use gpui::{
    App, AsyncWindowContext, Bounds, Context, Div, Entity, FocusHandle, Focusable as _,
    KeyDownEvent, KeyUpEvent, PinchEvent, Render, RenderImage, Role, ScrollEvent, SharedString,
    Stateful, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, div, prelude::*, px, size,
};
use image::RgbaImage;

use self::{
    canvas::Shown,
    controls::{IconButton, Press, ghost, pressable, small_raised},
    panel::{BackdropEvent, BackdropPanel},
    picture::{Picture, Sizes},
};
use super::overlays::Overlays;
use crate::{
    i18n::tr,
    identity::APP_ID,
    sharing,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, text_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, SANS, radius, theme},
        tooltip::{shortcut, tooltip},
    },
};

const DONE_TIME: Duration = Duration::from_millis(1600);
const FAILED_TIME: Duration = Duration::from_secs(6);
/// How far a notch of a wheel that turns in lines goes, for each line.
const LINE: f32 = 20.;

/// A picture to edit.
pub struct Source {
    pub path: PathBuf,
    /// Its pixels per point of the screen it was taken on.
    pub scale: f64,
    /// Whether the window closes after copying.
    pub close_after_copy: bool,
}

/// The edited picture, and what the person wants done with it.
pub enum Output {
    /// Put it on the clipboard, as [`crate::dictation::copy_picture`] does.
    /// `edited` when no file has these changes, which are gone if the window
    /// closes.
    Copy { picture: RgbaImage, edited: bool },
    /// Write it over the capture.
    Save { png: Vec<u8> },
    /// Write it to the file the person chose.
    SaveAs { png: Vec<u8>, to: PathBuf },
    /// Keep it as another capture and open that in the system's image app.
    Open { png: Vec<u8> },
}

/// Does what an [`Output`] asks. The window shows an error it gives.
pub type Target = Rc<dyn Fn(Output, &mut App) -> Task<Result<(), SharedString>>>;

/// Opens a picture in a window of its own.
pub fn open_editor_window(
    source: Source,
    target: Target,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<EditorWindow>> {
    let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
    let title = source.path.file_name().unwrap_or_default();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // The whole toolbar fits.
        window_min_size: Some(size(px(960.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.to_string_lossy().into_owned().into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        sharing::follow(window, cx);
        cx.new(|cx| EditorWindow::new(source, target, window, cx))
    })
}

/// The window: empty while the picture is read, then its editor.
pub struct EditorWindow {
    content: Content,
    focus: FocusHandle,
}

enum Content {
    Loading,
    Failed,
    Editor(Entity<CaptureEditor>),
}

impl EditorWindow {
    pub fn new(
        source: Source,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });
        let path = source.path.clone();
        let work = cx.background_spawn(async move { Picture::load(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.content = match loaded {
                    Ok(picture) => Content::Editor(
                        cx.new(|cx| CaptureEditor::new(picture, source, target, window, cx)),
                    ),
                    Err(error) => {
                        tracing::error!(%error, "could not open the capture");
                        Content::Failed
                    }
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

    /// `None` until the picture is read.
    pub fn editor(&self) -> Option<&Entity<CaptureEditor>> {
        match &self.content {
            Content::Editor(editor) => Some(editor),
            _ => None,
        }
    }

    fn may_close(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.editor()
            .is_none_or(|editor| editor.update(cx, |editor, cx| editor.may_close(window, cx)))
    }
}

impl Render for EditorWindow {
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
                Content::Loading | Content::Failed => {
                    view.track_focus(&self.focus)
                        .on_key_down(|event: &KeyDownEvent, window, _| {
                            let (key, held) = (&event.keystroke.key, event.keystroke.modifiers);
                            if key == "escape" || (key == "w" && (held.control || held.platform)) {
                                window.remove_window();
                            }
                        })
                }
            })
            .when(matches!(self.content, Content::Failed), |view| {
                let text = tr("This capture could not be opened.");
                view.flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .p_8()
                    .child(
                        div()
                            .id("capture-failed")
                            .a11y_status(text.clone(), true)
                            .child(text),
                    )
                    .child(
                        text_button("capture-close", tr("Close"), window)
                            .on_click(|_, window, _| window.remove_window()),
                    )
            })
    }
}

struct Status {
    text: SharedString,
    failed: bool,
    _timer: Task<()>,
}

pub struct CaptureEditor {
    editor: Editor,
    renderer: Arc<Renderer>,
    sizes: Sizes,
    source: Source,
    target: Target,
    focus: FocusHandle,
    keep_editing: FocusHandle,
    /// Where the text being typed is written.
    input: Option<(Entity<TextInput>, [Subscription; 2])>,
    text_family: SharedString,
    overlays: Entity<Overlays>,
    panel: Entity<BackdropPanel>,
    panel_open: bool,
    shown: Option<Shown>,
    drawing: Option<Task<()>>,
    /// Drawings that are not on screen anymore, to take off the graphics card.
    gone: Vec<Arc<RenderImage>>,
    status: Option<Status>,
    _subscriptions: [Subscription; 4],
}

impl CaptureEditor {
    fn new(
        picture: Picture,
        source: Source,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Picture {
            width,
            height,
            fonts,
            renderer,
            sizes,
        } = picture;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let overlays = cx.new(|_| Overlays::default());
        let panel = cx.new(|cx| BackdropPanel::new(overlays.clone(), focus.clone(), cx));
        let subscriptions = [
            cx.observe(&panel, |_, _, cx| cx.notify()),
            cx.subscribe_in(&panel, window, |this, _, event, window, cx| {
                this.set_backdrop(event, window, cx);
            }),
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
            cx.observe_window_activation(window, |this, window, _| {
                if !window.is_window_active() {
                    this.editor.blur();
                }
            }),
        ];
        Self {
            text_family: canvas::text_family(fonts.family()),
            editor: Editor::new(width, height, source.scale, fonts),
            renderer,
            sizes,
            source,
            target,
            focus,
            keep_editing: cx.focus_handle().tab_stop(true),
            input: None,
            overlays,
            panel,
            panel_open: false,
            shown: None,
            drawing: None,
            gone: Vec::new(),
            status: None,
            _subscriptions: subscriptions,
        }
    }

    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Editor) -> bool,
    ) {
        let confirming = self.editor.confirms_close();
        if change(&mut self.editor) {
            cx.notify();
        }
        self.follow(confirming, window, cx);
    }

    fn set_backdrop(&mut self, event: &BackdropEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |editor| match event {
            BackdropEvent::Backdrop(backdrop) => editor.preview_backdrop(backdrop.clone()),
            BackdropEvent::Aspect(aspect) => editor.preview_aspect(aspect),
            BackdropEvent::Settled => editor.settle_backdrop(),
            BackdropEvent::Unreadable => false,
        });
        if matches!(event, BackdropEvent::Unreadable) {
            self.say(tr("Something went wrong"), true, cx);
        }
    }

    /// Puts the focus where the editor's new state needs it.
    fn follow(&mut self, confirming: bool, window: &mut Window, cx: &mut Context<Self>) {
        match (self.editor.text_edit(), &self.input) {
            (Some(edit), None) => {
                let text = edit.text.clone();
                self.start_input(text, window, cx);
            }
            (None, Some((input, _))) => {
                if input.focus_handle(cx).is_focused(window) {
                    window.focus(&self.focus, cx);
                }
                self.input = None;
            }
            _ => {}
        }
        match (confirming, self.editor.confirms_close()) {
            (false, true) => window.focus(&self.keep_editing, cx),
            (true, false) => window.focus(&self.focus, cx),
            _ => {}
        }
    }

    fn start_input(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx)
                .multiline()
                .inline()
                .fill()
                .label(tr("Text"));
            input.set_text(text, cx);
            input.focus_at_end(window, cx);
            input
        });
        let focus = input.focus_handle(cx);
        let subscriptions = [
            cx.subscribe_in(&input, window, |this, input, event, window, cx| {
                if matches!(event, InputEvent::Changed) {
                    let text = input.read(cx).buffer.text.clone();
                    this.change(window, cx, |editor| editor.update_text(&text));
                }
            }),
            cx.on_blur(&focus, window, |this, window, cx| {
                this.change(window, cx, |editor| editor.commit_text());
            }),
        ];
        self.input = Some((input, subscriptions));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let held = stroke.modifiers;
        if stroke.key == "tab" {
            if held.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
            return;
        }
        let on_button = !self.focus.is_focused(window);
        if on_button && matches!(stroke.key.as_str(), "enter" | "space") {
            return;
        }
        let Some(key) = Key::named(&stroke.key) else {
            return;
        };
        let modifiers = Modifiers {
            shift: held.shift,
            alt: held.alt,
            command: held.control || held.platform,
        };
        let confirming = self.editor.confirms_close();
        let outcome = self.editor.key_down(key, modifiers, event.is_held);
        if outcome.handled {
            cx.stop_propagation();
        }
        if outcome.changed {
            cx.notify();
        }
        self.follow(confirming, window, cx);
        match outcome.request {
            Some(Request::Run(action)) => self.run(action, window, cx),
            Some(Request::Close) => window.remove_window(),
            None => {}
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = Key::named(&event.keystroke.key) {
            self.change(window, cx, |editor| editor.key_up(key));
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(LINE));
        let at = stage_point(event.position);
        let modifiers = Modifiers {
            shift: event.modifiers.shift,
            alt: event.modifiers.alt,
            command: event.modifiers.control || event.modifiers.platform,
        };
        self.change(window, cx, |editor| {
            editor.wheel(at, (-delta.x).into(), (-delta.y).into(), modifiers)
        });
    }

    fn pinch(&mut self, event: &PinchEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = stage_point(event.position);
        let factor = f64::from(1. + event.delta).max(0.1);
        self.change(window, cx, |editor| editor.zoom_by(factor, Some(at)));
    }

    /// Whether the window may close now. If not, it asks.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut may = false;
        self.change(window, cx, |editor| {
            may = editor.request_close();
            true
        });
        may
    }

    fn run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let mut job = None;
        self.change(window, cx, |editor| {
            job = editor.run(action);
            true
        });
        let Some(job) = job else {
            return;
        };
        self.status = None;
        let path = &self.source.path;
        let chosen = (action == Action::SaveAs).then(|| {
            let folder = path.parent().unwrap_or(path);
            let name = path.with_extension("png");
            let name = name.file_name().unwrap_or_default().to_string_lossy();
            cx.prompt_for_new_path(folder, Some(&name))
        });
        let work = Work {
            job,
            chosen,
            renderer: self.renderer.clone(),
            backdrop: self.panel.read(cx).kept_picture(),
            target: self.target.clone(),
        };
        cx.spawn_in(window, async move |this, cx| {
            let (job, outcome) = work.carry_out(cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finished(&job, outcome, window, cx);
            });
        })
        .detach();
    }

    /// `written` is false when the person gave up choosing where.
    fn finished(
        &mut self,
        job: &Job,
        outcome: Result<bool, SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = outcome == Ok(true);
        let settled = self.editor.finish(job, written);
        match outcome {
            Ok(true) => {
                let text = match job.action {
                    Action::Copy => tr("Copied"),
                    Action::Open => tr("Merged copy opened"),
                    Action::Save | Action::SaveAs => tr("Saved"),
                };
                self.say(text, false, cx);
            }
            Ok(false) => {}
            Err(error) if error.is_empty() => self.say(tr("Something went wrong"), true, cx),
            Err(error) => self.say(error, true, cx),
        }
        cx.notify();
        if settled && self.source.close_after_copy {
            window.remove_window();
        }
    }

    fn say(&mut self, text: SharedString, failed: bool, cx: &mut Context<Self>) {
        let time = if failed { FAILED_TIME } else { DONE_TIME };
        self.status = Some(Status {
            text,
            failed,
            _timer: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(time).await;
                let _ = this.update(cx, |this, cx| {
                    this.status = None;
                    cx.notify();
                });
            }),
        });
        cx.notify();
    }

    fn render_status(&self, window: &Window) -> Option<Stateful<Div>> {
        let colors = theme(window);
        let Status { text, failed, .. } = self.status.as_ref()?;
        Some(
            div()
                .id("capture-status")
                .a11y_status(text.clone(), *failed)
                .absolute()
                .top_3()
                .right_3()
                .max_w(px(320.))
                .truncate()
                .rounded(radius::MD)
                .px(px(10.))
                .py_1()
                .text_size(TEXT_XS)
                .line_height(px(16.))
                .font_weight(MEDIUM)
                .shadow_md()
                .map(|view| {
                    if *failed {
                        view.bg(colors.danger_bg).text_color(colors.danger)
                    } else {
                        view.bg(colors.bg_contrast)
                            .text_color(colors.primary_foreground)
                    }
                })
                .child(text.clone()),
        )
    }

    fn render_confirm(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let question = tr("Discard changes?");
        centered().top_3().child(
            bar("capture-discard", window)
                .a11y_group(Role::AlertDialog, question.clone())
                .pl_3()
                .child(div().mr_2().child(question))
                .child(
                    small_raised("discard", tr("Discard"), true, window)
                        .text_color(theme(window).danger)
                        .on_click(|_, window, _| window.remove_window())
                        .child(tr("Discard")),
                )
                .child(
                    small_ghost("keep-editing", tr("Keep editing"), window)
                        .track_focus(&self.keep_editing)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.change(window, cx, |editor| editor.keep_editing());
                        })),
                ),
        )
    }

    fn render_crop(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let ready = self.editor.crop_draft().is_some();
        let press = |view: Stateful<Div>, run: Press| {
            view.on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
        };
        centered().bottom_4().child(
            bar("capture-crop", window)
                .when(self.editor.has_crop(), |view| {
                    view.child(press(
                        small_ghost("crop-reset", tr("Reset crop"), window),
                        |this, window, cx| this.change(window, cx, |editor| editor.reset_crop()),
                    ))
                })
                .child(press(
                    small_ghost("crop-cancel", tr("Cancel"), window),
                    |this, window, cx| this.change(window, cx, |editor| editor.cancel_crop()),
                ))
                .child({
                    let view = pressable("crop-apply", tr("Crop"), ready, window)
                        .h_6()
                        .px(px(7.))
                        .rounded(radius::SM)
                        .bg(colors.bg_contrast)
                        .text_color(colors.primary_foreground)
                        .child(tr("Crop"));
                    if ready {
                        press(view, |this, window, cx| {
                            this.change(window, cx, |editor| editor.apply_crop());
                        })
                    } else {
                        view
                    }
                }),
        )
    }

    fn render_zoom(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let press = |view: Stateful<Div>, run: Press| {
            view.on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
        };
        let zoom = format!("{}%", (self.editor.shown_zoom() * 100.).round());
        bar("capture-zoom", window)
            .absolute()
            .right_3()
            .bottom_4()
            .gap_0()
            .child(press(
                IconButton::new("zoom-out", tr("Zoom out"), "MinusIcon")
                    .keys(shortcut("−", false))
                    .build(window),
                |this, window, cx| this.change(window, cx, |editor| editor.zoom_out()),
            ))
            .child(press(
                ghost(
                    "zoom-fit",
                    format!("{}, {zoom}", tr("Zoom to fit")).into(),
                    true,
                    window,
                )
                .h_6()
                .min_w_12()
                .px_1()
                .tooltip(tooltip(tr("Zoom to fit"), Some(shortcut("0", false))))
                .child(zoom),
                |this, window, cx| this.change(window, cx, |editor| editor.zoom_fit()),
            ))
            .child(press(
                IconButton::new("zoom-in", tr("Zoom in"), "PlusIcon")
                    .keys(shortcut("+", false))
                    .build(window),
                |this, window, cx| this.change(window, cx, |editor| editor.zoom_in()),
            ))
    }
}

/// From a place of the window to one of the canvas, which is under the toolbar.
fn stage_point(at: gpui::Point<gpui::Pixels>) -> Point {
    Point::new(at.x.into(), f64::from(at.y) - f64::from(toolbar::HEIGHT))
}

fn small_ghost(id: &'static str, label: SharedString, window: &Window) -> Stateful<Div> {
    ghost(id, label.clone(), true, window)
        .h_6()
        .px(px(7.))
        .rounded(radius::SM)
        .child(label)
}

/// What floats over the canvas.
fn bar(id: &'static str, window: &Window) -> Stateful<Div> {
    floating(window)
        .id(id)
        .debug_selector(|| id.into())
        .occlude()
        .flex()
        .items_center()
        .gap_1()
        .rounded(radius::LG)
        .p_1()
}

fn centered() -> Div {
    div().absolute().left_0().w_full().flex().justify_center()
}

/// A picture to draw and hand over.
struct Work {
    job: Job,
    /// The file being chosen, to save it as another.
    chosen: Option<oneshot::Receiver<anyhow::Result<Option<PathBuf>>>>,
    renderer: Arc<Renderer>,
    backdrop: Option<(String, Option<Arc<RgbaImage>>)>,
    target: Target,
}

impl Work {
    async fn carry_out(self, cx: &mut AsyncWindowContext) -> (Job, Result<bool, SharedString>) {
        let Self {
            job,
            chosen,
            renderer,
            backdrop,
            target,
        } = self;
        let to = match chosen {
            None => None,
            Some(chosen) => match chosen.await {
                Ok(Ok(Some(path))) => Some(path),
                Ok(Ok(None)) | Err(_) => return (job, Ok(false)),
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not ask where to save");
                    return (job, Err(SharedString::default()));
                }
            },
        };
        let (action, edited, doc) = (job.action, job.edited, job.doc.clone());
        let drawn = cx.background_spawn(async move {
            let backdrop = doc.backdrop.image.as_ref().and_then(|path| match backdrop {
                Some((kept, picture)) if kept == *path => picture,
                _ => panel::read_backdrop(path),
            });
            let picture = renderer.flatten(&doc, backdrop.as_deref());
            anyhow::Ok(match (action, to) {
                (Action::Copy, _) => Output::Copy { picture, edited },
                (Action::Open, _) => Output::Open {
                    png: to_png(&picture)?,
                },
                (Action::SaveAs, Some(to)) => Output::SaveAs {
                    png: to_png(&picture)?,
                    to,
                },
                _ => Output::Save {
                    png: to_png(&picture)?,
                },
            })
        });
        let outcome = match drawn.await {
            // Also when the window closed meanwhile.
            Ok(output) => (**cx).update(|cx| target(output, cx)).await,
            Err(error) => {
                tracing::error!(%error, "could not write the picture");
                Err(SharedString::default())
            }
        };
        (job, outcome.map(|()| true))
    }
}

impl Render for CaptureEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let panel = self.panel_open && !self.editor.is_cropping();
        let area = window.viewport_size();
        let beside = if panel { panel::WIDTH } else { 0. };
        self.editor.set_stage(Stage {
            width: (f64::from(area.width) - f64::from(beside)).max(1.),
            height: (f64::from(area.height) - f64::from(toolbar::HEIGHT)).max(1.),
        });
        let main = div()
            .id("capture-editor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_toolbar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("capture-stage")
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .bg(colors.layer_2)
                            .on_scroll(cx.listener(Self::scroll))
                            .on_pinch(cx.listener(Self::pinch))
                            .child(self.render_canvas(window, cx))
                            .children(self.render_text(cx))
                            .children(self.render_status(window))
                            .when(self.editor.confirms_close(), |view| {
                                view.child(self.render_confirm(window, cx))
                            })
                            .when(self.editor.is_cropping(), |view| {
                                view.child(self.render_crop(window, cx))
                            })
                            .child(self.render_zoom(window, cx)),
                    )
                    .when(panel, |view| {
                        let doc = self.editor.doc();
                        self.panel
                            .update(cx, |panel, _| panel.show(&doc.backdrop, &doc.aspect));
                        view.child(
                            div()
                                .id("capture-background")
                                .w(px(panel::WIDTH))
                                .h_full()
                                .flex_shrink_0()
                                .overflow_y_scroll()
                                .border_l_1()
                                .border_color(colors.border)
                                .bg(colors.layer_1)
                                .p_4()
                                .child(self.panel.clone()),
                        )
                    }),
            );
        // Beside the editor, so that what is typed in a list is no shortcut.
        div()
            .size_full()
            .relative()
            .child(main)
            .child(self.overlays.clone())
    }
}
