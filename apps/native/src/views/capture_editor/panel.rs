use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

use anlg_capture_editor::{
    ANGLE, ASPECTS, Backdrop, Color, Doc, GRADIENTS, Layer, PADDING, PLAIN, RADIUS, SHADOW,
    Slider as Range, load_backdrop, render_backdrop,
};
use gpui::{
    Bounds, Context, Div, Entity, EventEmitter, FocusHandle, Hsla, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, PathPromptOptions, Pixels, Render,
    RenderImage, Role, SharedString, Stateful, Task, Window, canvas, div, img, prelude::*, px,
};
use image::{RgbaImage, imageops::thumbnail};

use super::{
    color_picker::ColorPicker,
    controls::{pressable, small_raised},
    picture::to_render,
};
use crate::{
    i18n::{fill, tr},
    ui::{
        a11y::{Accessible, toggled},
        components::{TEXT, TEXT_XS, icon, raise},
        theme::{MEDIUM, radius, theme},
        tooltip::tooltip,
    },
    views::{
        menu::MenuItem,
        overlays::{Anchor, Overlays},
    },
};

pub(super) const WIDTH: f32 = 256.;
const SWATCH: f32 = 30.;
const KNOB: f32 = 14.;
/// What the picker starts with when there is no color.
const FIRST_COLOR: Color = Color(0x6366f1);

pub(in crate::views) fn to_hsla(color: Color) -> Hsla {
    gpui::rgb(color.0).into()
}

/// A background picture; `full` is `None` when it could not be read.
pub(super) struct BackdropPicture {
    path: String,
    full: Option<Arc<RgbaImage>>,
    preview: Option<Arc<RenderImage>>,
}

/// Takes a while: not for the main thread.
pub(super) fn read_backdrop(path: &str) -> Option<Arc<RgbaImage>> {
    match load_backdrop(path.as_ref()) {
        Ok(picture) => Some(Arc::new(picture)),
        Err(error) => {
            tracing::error!(%error, "could not read the background picture");
            None
        }
    }
}

impl BackdropPicture {
    fn load(path: String) -> Self {
        let full = read_backdrop(&path);
        let preview = full.as_ref().map(|picture| {
            let share = (f64::from(WIDTH) * 2. / f64::from(picture.width())).min(1.);
            let side = |length: u32| ((f64::from(length) * share) as u32).max(1);
            to_render(thumbnail(
                &**picture,
                side(picture.width()),
                side(picture.height()),
            ))
        });
        Self {
            path,
            full,
            preview,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Angle,
    Padding,
    Radius,
    Shadow,
}

impl Control {
    fn range(self) -> &'static Range {
        match self {
            Self::Angle => &ANGLE,
            Self::Padding => &PADDING,
            Self::Radius => &RADIUS,
            Self::Shadow => &SHADOW,
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Angle => tr("Angle"),
            Self::Padding => tr("Margin"),
            Self::Radius => tr("Rounded corners"),
            Self::Shadow => tr("Shadow"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Angle => "slider-angle",
            Self::Padding => "slider-margin",
            Self::Radius => "slider-corners",
            Self::Shadow => "slider-shadow",
        }
    }

    fn of(self, backdrop: &Backdrop) -> f64 {
        match self {
            Self::Angle => backdrop.angle,
            Self::Padding => backdrop.padding,
            Self::Radius => backdrop.radius,
            Self::Shadow => backdrop.shadow,
        }
    }

    fn set(self, backdrop: &mut Backdrop, value: f64) {
        *match self {
            Self::Angle => &mut backdrop.angle,
            Self::Padding => &mut backdrop.padding,
            Self::Radius => &mut backdrop.radius,
            Self::Shadow => &mut backdrop.shadow,
        } = value;
    }

    fn text(self, value: f64) -> String {
        match self {
            Self::Angle => format!("{}°", value.round()),
            Self::Radius => format!("{}%", (value / RADIUS.max * 100.).round()),
            _ => format!("{}%", (value * 100.).round()),
        }
    }
}

struct Slider {
    focus: FocusHandle,
    track: Rc<Cell<Bounds<Pixels>>>,
}

pub(in crate::views) enum BackdropEvent {
    /// Shown while it is being chosen.
    Backdrop(Backdrop),
    Aspect(String),
    /// What was shown stays, as one step to undo.
    Settled,
    /// The chosen picture can't be read.
    Unreadable,
}

/// The background around a picture or a recording. What it shows is what its
/// owner last gave it.
pub(in crate::views) struct BackdropPanel {
    backdrop: Backdrop,
    aspect: String,
    picture: Option<BackdropPicture>,
    loading: Option<(String, Task<()>)>,
    sliders: [Slider; 4],
    held: Option<Control>,
    gradients: Vec<Arc<RenderImage>>,
    shape: Anchor,
    color: Anchor,
    asking: bool,
    overlays: Entity<Overlays>,
    /// Where the focus goes from a control.
    outside: FocusHandle,
}

impl EventEmitter<BackdropEvent> for BackdropPanel {}

fn swatch(colors: &[Color]) -> Arc<RenderImage> {
    let side = SWATCH as u32 * 2;
    gradient(colors, Backdrop::default().angle, (side, side))
}

/// Some colors, one after the other, over a picture of this many pixels.
pub(in crate::views) fn gradient(
    colors: &[Color],
    angle: f64,
    (width, height): (u32, u32),
) -> Arc<RenderImage> {
    let mut doc = Doc::new(width, height, 1.);
    doc.backdrop.colors = colors.to_vec();
    doc.backdrop.angle = angle;
    let layer = Layer {
        region: doc.bounds(),
        doc: Arc::new(doc),
        pixels: 1.,
        cropping: false,
    };
    to_render(render_backdrop(&layer, None))
}

pub(in crate::views) fn section(title: SharedString, window: &Window) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .font_weight(MEDIUM)
            .text_color(theme(window).muted_foreground)
            .child(title),
    )
}

impl BackdropPanel {
    pub fn new(overlays: Entity<Overlays>, outside: FocusHandle, cx: &mut Context<Self>) -> Self {
        Self {
            backdrop: Backdrop::default(),
            aspect: "auto".into(),
            picture: None,
            loading: None,
            sliders: std::array::from_fn(|_| Slider {
                focus: cx.focus_handle().tab_stop(true),
                track: Rc::default(),
            }),
            held: None,
            gradients: GRADIENTS.iter().map(|colors| swatch(colors)).collect(),
            shape: Anchor::default(),
            color: Anchor::default(),
            asking: false,
            overlays,
            outside,
        }
    }

    pub fn show(&mut self, backdrop: &Backdrop, aspect: &str) {
        if self.backdrop != *backdrop {
            self.backdrop = backdrop.clone();
        }
        if self.aspect != aspect {
            self.aspect = aspect.to_owned();
        }
    }

    /// The picture at `path`: `None` until it is read, and `Some(None)` when it
    /// can't be.
    #[allow(clippy::option_option)]
    pub fn read_picture(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Option<Option<Arc<RgbaImage>>> {
        if let Some(picture) = self.picture.as_ref().filter(|kept| kept.path == path) {
            return Some(picture.full.clone());
        }
        if self.loading.as_ref().is_none_or(|(kept, _)| kept != path) {
            let wanted = path.to_owned();
            let work = cx.background_spawn(async move { BackdropPicture::load(wanted) });
            let task = cx.spawn(async move |this, cx| {
                let picture = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.loading = None;
                    this.picture = Some(picture);
                    cx.notify();
                });
            });
            self.loading = Some((path.to_owned(), task));
        }
        None
    }

    /// The background picture that was read, with its path.
    pub fn kept_picture(&self) -> Option<(String, Option<Arc<RgbaImage>>)> {
        let kept = self.picture.as_ref()?;
        Some((kept.path.clone(), kept.full.clone()))
    }

    fn preview(&mut self, backdrop: Backdrop, cx: &mut Context<Self>) {
        self.backdrop = backdrop.clone();
        cx.emit(BackdropEvent::Backdrop(backdrop));
        cx.notify();
    }

    fn settle(&mut self, cx: &mut Context<Self>) {
        cx.emit(BackdropEvent::Settled);
    }

    fn pick_colors(&mut self, colors: &[Color], cx: &mut Context<Self>) {
        let backdrop = self.backdrop.with_colors(colors);
        self.preview(backdrop, cx);
        self.settle(cx);
    }

    /// Asks for a picture and reads it before showing it, because it may be
    /// something else.
    fn choose_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        self.asking = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let path: Option<PathBuf> = match chosen.await {
                Ok(Ok(Some(files))) => files.into_iter().next(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not ask for a picture");
                    None
                }
            };
            let picture = match path {
                Some(path) => Some(
                    cx.background_spawn(async move {
                        BackdropPicture::load(path.to_string_lossy().into_owned())
                    })
                    .await,
                ),
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.asking = false;
                cx.notify();
                let Some(picture) = picture else {
                    return;
                };
                if picture.full.is_none() {
                    cx.emit(BackdropEvent::Unreadable);
                    return;
                }
                let backdrop = this.backdrop.with_image(picture.path.clone());
                this.picture = Some(picture);
                this.preview(backdrop, cx);
                this.settle(cx);
            });
        })
        .detach();
    }

    fn open_shapes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.aspect.clone();
        let editor = cx.weak_entity();
        let items = ASPECTS
            .iter()
            .map(|aspect| {
                let editor = editor.clone();
                MenuItem::choice(shape_label(aspect), current == *aspect, move |_, cx| {
                    let _ = editor.update(cx, |this, cx| {
                        this.aspect = (*aspect).to_owned();
                        cx.emit(BackdropEvent::Aspect(this.aspect.clone()));
                        this.settle(cx);
                    });
                })
            })
            .collect();
        let position = self.shape.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn open_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backdrop = &self.backdrop;
        let color = backdrop.colors.first().copied().unwrap_or(FIRST_COLOR);
        let editor = cx.weak_entity();
        let changed = move |color: Color, settled: bool, _: &mut Window, cx: &mut gpui::App| {
            let _ = editor.update(cx, |this, cx| {
                let backdrop = this.backdrop.with_colors(&[color]);
                this.preview(backdrop, cx);
                if settled {
                    this.settle(cx);
                }
            });
        };
        let picker = cx.new(|cx| ColorPicker::new(color, changed, window, cx));
        let position = self.color.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn slide(&mut self, control: Control, value: f64, cx: &mut Context<Self>) {
        let range = control.range();
        let mut backdrop = self.backdrop.or_start();
        let value = (value / range.step).round() * range.step;
        control.set(&mut backdrop, value.clamp(0., range.max));
        self.preview(backdrop, cx);
    }

    fn slide_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(control) = self.held else {
            return;
        };
        let track = self.sliders[control as usize].track.get();
        let share = (x - track.left() - px(KNOB / 2.)) / (track.size.width - px(KNOB));
        let value = f64::from(share.clamp(0., 1.)) * control.range().max;
        self.slide(control, value, cx);
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            self.settle(cx);
        }
    }

    fn slider_key(
        &mut self,
        control: Control,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (range, value) = (control.range(), control.of(&self.backdrop.or_start()));
        let value = match event.keystroke.key.as_str() {
            "left" | "down" => value - range.step,
            "right" | "up" => value + range.step,
            "pageup" => value + range.max / 10.,
            "pagedown" => value - range.max / 10.,
            "home" => 0.,
            "end" => range.max,
            "escape" => {
                window.focus(&self.outside, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        self.slide(control, value, cx);
        cx.stop_propagation();
    }

    fn render_slider(
        &self,
        control: Control,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let range = control.range();
        let value = control.of(&self.backdrop);
        let share = (value / range.max).clamp(0., 1.) as f32;
        let Slider { focus, track } = &self.sliders[control as usize];
        let track = track.clone();
        let entity = cx.entity();
        let line = || {
            div()
                .absolute()
                .top(px(KNOB / 2. - 2.))
                .h_1()
                .rounded_full()
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .child(
                div().flex().justify_between().child(control.label()).child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(control.text(value)),
                ),
            )
            .child(
                div()
                    .id(control.id())
                    .debug_selector(|| control.id().into())
                    .role(Role::Slider)
                    .aria_label(control.label())
                    .aria_value(control.text(value))
                    .aria_numeric_value(value)
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(range.max)
                    .aria_numeric_value_step(range.step)
                    .track_focus(focus)
                    .relative()
                    .w_full()
                    .h(px(KNOB))
                    .rounded(radius::SM)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.held = Some(control);
                            this.slide_to(event.position.x, cx);
                        }),
                    )
                    .on_key_down(cx.listener(move |this, event, window, cx| {
                        this.slider_key(control, event, window, cx);
                    }))
                    .on_key_up(cx.listener(|this, _, _, cx| this.settle(cx)))
                    .child(
                        canvas(
                            move |bounds, _, _| track.set(bounds),
                            move |_, (), window, _| {
                                let moved = entity.clone();
                                window.on_mouse_event(
                                    move |event: &MouseMoveEvent, phase, _, cx| {
                                        moved.update(cx, |this, cx| {
                                            if phase.bubble() && this.held == Some(control) {
                                                this.slide_to(event.position.x, cx);
                                            }
                                        });
                                    },
                                );
                                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                    if phase.capture() {
                                        entity.update(cx, |this, cx| this.let_go(cx));
                                    }
                                });
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(line().w_full().bg(colors.border_strong))
                    .child(line().w(gpui::relative(share)).bg(colors.foreground))
                    .child(
                        div().absolute().left_0().right(px(KNOB)).h_full().child(
                            div()
                                .id((control.id(), 1_usize))
                                .track_focus(focus)
                                .absolute()
                                .left(gpui::relative(share))
                                .size(px(KNOB))
                                .rounded_full()
                                .bg(colors.foreground)
                                .border_2()
                                .border_color(colors.foreground)
                                .focus_visible(|view| view.border_color(colors.layer_1)),
                        ),
                    ),
            )
    }

    fn swatch(
        &self,
        id: (&'static str, usize),
        label: SharedString,
        colors: &'static [Color],
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let backdrop = &self.backdrop;
        let on = backdrop.image.is_none() && backdrop.colors == colors;
        pressable(id, label, true, window)
            .relative()
            .h(px(SWATCH))
            .border_0()
            .aria_toggled(toggled(on))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.pick_colors(colors, cx);
            }))
            .child(match colors {
                [color] => div()
                    .absolute()
                    .inset_0()
                    .rounded(radius::MD)
                    .bg(to_hsla(*color))
                    .into_any_element(),
                _ => img(self.gradients[id.1].clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill)
                    .rounded(radius::MD)
                    .into_any_element(),
            })
            .child(edge())
            .when(on, |view| {
                view.child(
                    div()
                        .absolute()
                        .inset(px(-4.))
                        .rounded(px(10.))
                        .border_2()
                        .border_color(theme(window).foreground),
                )
            })
    }
}

impl Render for BackdropPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let window = &*window;
        let colors = theme(window);
        let backdrop = &self.backdrop;
        let on = backdrop.is_shown();
        let preview = self
            .picture
            .as_ref()
            .filter(|kept| Some(&kept.path) == backdrop.image.as_ref())
            .and_then(|kept| kept.preview.clone());
        let gradients = GRADIENTS.iter().enumerate().map(|(index, colors)| {
            let label = fill(tr("Gradient {0}"), "0", &(index + 1).to_string());
            self.swatch(("gradient", index), label, colors, window, cx)
        });
        let plain = PLAIN.iter().enumerate().map(|(index, color)| {
            let colors = std::slice::from_ref(color);
            self.swatch(
                ("plain", index),
                color.to_string().into(),
                colors,
                window,
                cx,
            )
        });
        let grid = |id: &'static str, label| {
            div()
                .id(id)
                .a11y_group(Role::Group, label)
                .grid()
                .grid_cols(6)
                .gap_2()
        };
        let shape = shape_label(&self.aspect);
        let first = backdrop.colors.first().copied().unwrap_or(FIRST_COLOR);
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                section(tr("Shape"), window)
                    .child(
                        raise(
                            pressable(
                                "shape",
                                format!("{}: {shape}", tr("Shape")).into(),
                                true,
                                window,
                            ),
                            window,
                        )
                        .relative()
                        .h_7()
                        .w_full()
                        .justify_between()
                        .pl_2()
                        .pr(px(6.))
                        .bg(colors.card)
                        .font_weight(gpui::FontWeight::NORMAL)
                        .on_click(cx.listener(|this, _, window, cx| this.open_shapes(window, cx)))
                        .child(self.shape.track())
                        .child(shape)
                        .child(icon(
                            "ArrowDown01Icon",
                            px(16.),
                            colors.icon_muted,
                        )),
                    )
                    .when(!on && self.aspect != "auto", |view| {
                        view.child(
                            div()
                                .text_size(TEXT_XS)
                                .line_height(px(16.))
                                .text_color(colors.muted_foreground)
                                .child(tr("The space around it shows the background you pick.")),
                        )
                    }),
            )
            .child(
                section(tr("Background"), window)
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap_2()
                            .child(
                                small_raised("background-none", tr("None"), on, window)
                                    .aria_toggled(toggled(!on))
                                    .when(on, |view| {
                                        view.on_click(cx.listener(|this, _, _, cx| {
                                            this.preview(Backdrop::default(), cx);
                                            this.settle(cx);
                                        }))
                                    })
                                    .child(tr("None")),
                            )
                            .child(
                                small_raised(
                                    "background-picture",
                                    tr("Picture…"),
                                    !self.asking,
                                    window,
                                )
                                .when(!self.asking, |view| {
                                    view.on_click(cx.listener(|this, _, window, cx| {
                                        this.choose_picture(window, cx);
                                    }))
                                })
                                .child(icon("Image01Icon", px(14.), colors.text_base))
                                .child(tr("Picture…")),
                            ),
                    )
                    .children(preview.map(|preview| {
                        img(preview)
                            .w_full()
                            .h(px(125.))
                            .rounded(radius::MD)
                            .object_fit(ObjectFit::Cover)
                    }))
                    .child(grid("gradients", tr("Gradients")).children(gradients))
                    .child(
                        grid("plain-colors", tr("Colors")).children(plain).child(
                            pressable("another-color", tr("Another color"), true, window)
                                .relative()
                                .col_span(2)
                                .h(px(SWATCH))
                                .border_0()
                                .tooltip(tooltip(tr("Another color"), None))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.open_colors(window, cx)),
                                )
                                .child(self.color.track())
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .p(px(3.))
                                        .rounded(radius::MD)
                                        .border_1()
                                        .border_color(colors.border_strong)
                                        .child(
                                            div()
                                                .size_full()
                                                .rounded(radius::SM)
                                                .bg(to_hsla(first)),
                                        ),
                                ),
                        ),
                    )
                    .when(
                        backdrop.image.is_none() && backdrop.colors.len() > 1,
                        |view| view.child(self.render_slider(Control::Angle, window, cx)),
                    ),
            )
            .when(on, |view| {
                view.child(
                    section(tr("Frame"), window).children(
                        [Control::Padding, Control::Radius, Control::Shadow]
                            .map(|control| self.render_slider(control, window, cx)),
                    ),
                )
            })
            .text_size(TEXT)
    }
}

/// The thin line around a color, which may be the panel's own.
fn edge() -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(radius::MD)
        .border_1()
        .border_color(gpui::rgba(0x0000001f))
}

fn shape_label(aspect: &str) -> SharedString {
    if aspect == "auto" {
        tr("Original")
    } else {
        aspect.to_owned().into()
    }
}
