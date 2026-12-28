use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

use anlg_capture_editor::{
    ANGLE, ASPECTS, Backdrop, Color, Doc, GRADIENTS, Layer, PADDING, PLAIN, RADIUS, SHADOW,
    Slider as Range, load_backdrop, render_backdrop,
};
use gpui::{
    Bounds, Context, Div, FocusHandle, Hsla, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, PathPromptOptions, Pixels, RenderImage, Role,
    SharedString, Stateful, Window, canvas, div, img, prelude::*, px,
};
use image::{RgbaImage, imageops::thumbnail};

use super::{
    CaptureEditor,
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
    views::{menu::MenuItem, overlays::Anchor},
};

pub(super) const WIDTH: f32 = 256.;
const SWATCH: f32 = 30.;
const KNOB: f32 = 14.;
/// What the picker starts with when there is no color.
const FIRST_COLOR: Color = Color(0x6366f1);

pub(super) fn to_hsla(color: Color) -> Hsla {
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

/// What the panel keeps between two draws.
pub(super) struct Panel {
    sliders: [Slider; 4],
    held: Option<Control>,
    gradients: Vec<Arc<RenderImage>>,
    shape: Anchor,
    color: Anchor,
    asking: bool,
}

impl Panel {
    pub fn new(cx: &mut Context<CaptureEditor>) -> Self {
        Self {
            sliders: std::array::from_fn(|_| Slider {
                focus: cx.focus_handle().tab_stop(true),
                track: Rc::default(),
            }),
            held: None,
            gradients: GRADIENTS.iter().map(|colors| gradient(colors)).collect(),
            shape: Anchor::default(),
            color: Anchor::default(),
            asking: false,
        }
    }
}

fn gradient(colors: &[Color]) -> Arc<RenderImage> {
    let side = SWATCH as u32 * 2;
    let mut doc = Doc::new(side, side, 1.);
    doc.backdrop.colors = colors.to_vec();
    let layer = Layer {
        region: doc.bounds(),
        doc: Arc::new(doc),
        pixels: 1.,
        cropping: false,
    };
    to_render(render_backdrop(&layer, None))
}

fn section(title: SharedString, window: &Window) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .font_weight(MEDIUM)
            .text_color(theme(window).muted_foreground)
            .child(title),
    )
}

impl CaptureEditor {
    /// The picture at `path`: `None` until it is read, and `Some(None)` when it
    /// can't be.
    #[allow(clippy::option_option)]
    pub(super) fn backdrop_picture(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Option<Option<Arc<RgbaImage>>> {
        if let Some(picture) = self.backdrop.as_ref().filter(|kept| kept.path == path) {
            return Some(picture.full.clone());
        }
        if self.loading.as_ref().is_none_or(|(kept, _)| kept != path) {
            let wanted = path.to_owned();
            let work = cx.background_spawn(async move { BackdropPicture::load(wanted) });
            let task = cx.spawn(async move |this, cx| {
                let picture = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.loading = None;
                    this.backdrop = Some(picture);
                    cx.notify();
                });
            });
            self.loading = Some((path.to_owned(), task));
        }
        None
    }

    /// The background picture that was read, with its path.
    pub(super) fn kept_backdrop(&self) -> Option<(String, Option<Arc<RgbaImage>>)> {
        let kept = self.backdrop.as_ref()?;
        Some((kept.path.clone(), kept.full.clone()))
    }

    fn preview(&mut self, backdrop: Backdrop, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |editor| editor.preview_backdrop(backdrop));
    }

    pub(super) fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |editor| editor.settle_backdrop());
    }

    fn pick_colors(&mut self, colors: &[Color], window: &mut Window, cx: &mut Context<Self>) {
        let backdrop = self.editor.doc().backdrop.with_colors(colors);
        self.preview(backdrop, window, cx);
        self.settle(window, cx);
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
        self.panel.asking = true;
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
            let _ = this.update_in(cx, |this, window, cx| {
                this.panel.asking = false;
                cx.notify();
                let Some(picture) = picture else {
                    return;
                };
                if picture.full.is_none() {
                    this.say(tr("Something went wrong"), true, cx);
                    return;
                }
                let backdrop = this.editor.doc().backdrop.with_image(picture.path.clone());
                this.backdrop = Some(picture);
                this.preview(backdrop, window, cx);
                this.settle(window, cx);
            });
        })
        .detach();
    }

    fn open_shapes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.editor.doc().aspect.clone();
        let editor = cx.weak_entity();
        let items = ASPECTS
            .iter()
            .map(|aspect| {
                let editor = editor.clone();
                MenuItem::choice(
                    shape_label(aspect),
                    current == *aspect,
                    move |window, cx| {
                        let _ = editor.update(cx, |this, cx| {
                            this.change(window, cx, |editor| {
                                editor.preview_aspect(aspect) | editor.settle_backdrop()
                            });
                        });
                    },
                )
            })
            .collect();
        let position = self.panel.shape.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn open_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backdrop = &self.editor.doc().backdrop;
        let color = backdrop.colors.first().copied().unwrap_or(FIRST_COLOR);
        let editor = cx.weak_entity();
        let changed =
            move |color: Color, settled: bool, window: &mut Window, cx: &mut gpui::App| {
                let _ = editor.update(cx, |this, cx| {
                    let backdrop = this.editor.doc().backdrop.with_colors(&[color]);
                    this.preview(backdrop, window, cx);
                    if settled {
                        this.settle(window, cx);
                    }
                });
            };
        let picker = cx.new(|cx| ColorPicker::new(color, changed, window, cx));
        let position = self.panel.color.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn slide(&mut self, control: Control, value: f64, window: &mut Window, cx: &mut Context<Self>) {
        let range = control.range();
        let mut backdrop = self.editor.doc().backdrop.or_start();
        let value = (value / range.step).round() * range.step;
        control.set(&mut backdrop, value.clamp(0., range.max));
        self.preview(backdrop, window, cx);
    }

    fn slide_to(&mut self, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let Some(control) = self.panel.held else {
            return;
        };
        let track = self.panel.sliders[control as usize].track.get();
        let share = (x - track.left() - px(KNOB / 2.)) / (track.size.width - px(KNOB));
        let value = f64::from(share.clamp(0., 1.)) * control.range().max;
        self.slide(control, value, window, cx);
    }

    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel.held.take().is_some() {
            self.settle(window, cx);
        }
    }

    fn slider_key(
        &mut self,
        control: Control,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (range, value) = (
            control.range(),
            control.of(&self.editor.doc().backdrop.or_start()),
        );
        let value = match event.keystroke.key.as_str() {
            "left" | "down" => value - range.step,
            "right" | "up" => value + range.step,
            "pageup" => value + range.max / 10.,
            "pagedown" => value - range.max / 10.,
            "home" => 0.,
            "end" => range.max,
            "escape" => {
                window.focus(&self.focus, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        self.slide(control, value, window, cx);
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
        let value = control.of(&self.editor.doc().backdrop);
        let share = (value / range.max).clamp(0., 1.) as f32;
        let Slider { focus, track } = &self.panel.sliders[control as usize];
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
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.panel.held = Some(control);
                            this.slide_to(event.position.x, window, cx);
                        }),
                    )
                    .on_key_down(cx.listener(move |this, event, window, cx| {
                        this.slider_key(control, event, window, cx);
                    }))
                    .on_key_up(cx.listener(|this, _, window, cx| this.settle(window, cx)))
                    .child(
                        canvas(
                            move |bounds, _, _| track.set(bounds),
                            move |_, (), window, _| {
                                let moved = entity.clone();
                                window.on_mouse_event(
                                    move |event: &MouseMoveEvent, phase, window, cx| {
                                        moved.update(cx, |this, cx| {
                                            if phase.bubble() && this.panel.held == Some(control) {
                                                this.slide_to(event.position.x, window, cx);
                                            }
                                        });
                                    },
                                );
                                window.on_mouse_event(
                                    move |_: &MouseUpEvent, phase, window, cx| {
                                        if phase.capture() {
                                            entity.update(cx, |this, cx| this.let_go(window, cx));
                                        }
                                    },
                                );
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
        let backdrop = &self.editor.doc().backdrop;
        let on = backdrop.image.is_none() && backdrop.colors == colors;
        pressable(id, label, true, window)
            .relative()
            .h(px(SWATCH))
            .border_0()
            .aria_toggled(toggled(on))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_colors(colors, window, cx);
            }))
            .child(match colors {
                [color] => div()
                    .absolute()
                    .inset_0()
                    .rounded(radius::MD)
                    .bg(to_hsla(*color))
                    .into_any_element(),
                _ => img(self.panel.gradients[id.1].clone())
                    .absolute()
                    .inset_0()
                    .size_full()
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

    pub(super) fn render_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let doc = self.editor.doc();
        let backdrop = &doc.backdrop;
        let on = backdrop.is_shown();
        let preview = self
            .backdrop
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
        let shape = shape_label(&doc.aspect);
        let first = backdrop.colors.first().copied().unwrap_or(FIRST_COLOR);
        div()
            .id("capture-background")
            .w(px(WIDTH))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.layer_1)
            .p_4()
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
                        .child(self.panel.shape.track())
                        .child(shape)
                        .child(icon(
                            "ArrowDown01Icon",
                            px(16.),
                            colors.icon_muted,
                        )),
                    )
                    .when(!on && doc.aspect != "auto", |view| {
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
                                        view.on_click(cx.listener(|this, _, window, cx| {
                                            this.preview(Backdrop::default(), window, cx);
                                            this.settle(window, cx);
                                        }))
                                    })
                                    .child(tr("None")),
                            )
                            .child(
                                small_raised(
                                    "background-picture",
                                    tr("Picture…"),
                                    !self.panel.asking,
                                    window,
                                )
                                .when(!self.panel.asking, |view| {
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
                                .child(self.panel.color.track())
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
