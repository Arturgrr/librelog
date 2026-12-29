use std::sync::Arc;

use anlg_capture_editor::{Color, Rect, SHADOW_ALPHA, SHADOW_BLUR, SHADOW_DROP};
use anlg_capture_engine::CameraPlace;
use gpui::{
    AnyElement, Bounds, BoxShadow, Context, Div, KeyDownEvent, MouseButton, MouseDownEvent,
    ObjectFit, Pixels, Point, RenderImage, SharedString, Window, canvas, div, img, point,
    prelude::*, px, relative, size,
};

use super::{
    VideoEditor, drawn,
    layout::{
        Size, WHOLE, aimed, frame_padding, has_backdrop, output_shape, video_frame, viewport,
    },
    timeline::Grab,
    tracks::{
        KEYS_ALPHA, KEYS_BELOW, KEYS_PADDING, KEYS_RADIUS, KEYS_SIZE, RING_ALPHA, RING_EDGE,
        RING_LINE, camera_at, click_radius, clicks_at, keys_at, move_camera, resize_camera,
    },
};
use crate::{
    i18n::tr,
    ui::{a11y::Accessible, theme::theme},
    views::{
        capture_editor::panel::{gradient, to_hsla},
        video::cover,
    },
};

const PAD: f64 = 24.;
/// The longest side of a gradient, which is as smooth when it is stretched.
const GRADIENT: f64 = 256.;

/// The colors around the picture, drawn for the shape of the output.
#[derive(Clone)]
pub struct Gradient {
    colors: Vec<Color>,
    angle: f64,
    size: (u32, u32),
    image: Arc<RenderImage>,
}

fn length(value: f64) -> Pixels {
    px(value as f32)
}

/// A place given as shares of the whole.
fn placed(place: Rect) -> Div {
    div()
        .absolute()
        .left(relative(place.x as f32))
        .top(relative(place.y as f32))
        .w(relative(place.width as f32))
        .h(relative(place.height as f32))
}

/// Where the whole picture goes, so that only the part of `view` is in `frame`.
fn zoomed(frame: Bounds<Pixels>, view: Rect) -> Bounds<Pixels> {
    let whole = size(
        frame.size.width / view.width as f32,
        frame.size.height / view.height as f32,
    );
    let from = point(whole.width * view.x as f32, whole.height * view.y as f32);
    Bounds::new(frame.origin - from, whole)
}

impl VideoEditor {
    fn gradient(
        &mut self,
        colors: Vec<Color>,
        angle: f64,
        output: Size,
        cx: &mut Context<Self>,
    ) -> Arc<RenderImage> {
        let share = GRADIENT / output.width.max(output.height).max(1.);
        let side = |length: f64| ((length * share).round() as u32).max(1);
        let size = (side(output.width), side(output.height));
        if let Some(kept) = &self.gradient
            && kept.colors == colors
            && kept.angle == angle
            && kept.size == size
        {
            return kept.image.clone();
        }
        let image = gradient(&colors, angle, size);
        let before = self.gradient.replace(Gradient {
            colors,
            angle,
            size,
            image: image.clone(),
        });
        if let Some(before) = before {
            cx.defer(move |cx| cx.drop_image(before.image, None));
        }
        image
    }

    /// What is behind the picture: nothing for black.
    fn render_backdrop(&mut self, output: Size, cx: &mut Context<Self>) -> Option<AnyElement> {
        let backdrop = drawn(&self.state.edit().backdrop);
        self.backdrops.update(cx, |pictures, cx| {
            let shown = backdrop.image.as_deref();
            pictures.keep(|path| path.to_str() == shown, cx);
        });
        if let Some(path) = backdrop.image.as_ref().filter(|path| !path.is_empty()) {
            // The panel shows it small.
            self.panel
                .update(cx, |panel, cx| panel.read_picture(path, cx));
            let picture = self
                .backdrops
                .update(cx, |pictures, cx| pictures.get(path.as_ref(), cx))
                .picture()?;
            return Some(
                img(picture)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
            );
        }
        match backdrop.colors.as_slice() {
            [] => None,
            [color] => Some(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .bg(to_hsla(*color))
                    .into_any_element(),
            ),
            _ => {
                let image = self.gradient(backdrop.colors, backdrop.angle, output, cx);
                Some(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Fill)
                        .into_any_element(),
                )
            }
        }
    }

    /// What the export will show at the playhead.
    pub(super) fn render_preview(
        &mut self,
        room: Size,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let video = self.state.size();
        let shape = output_shape(video, &self.state.edit().aspect);
        let fit = ((room.width - PAD * 2.) / shape.width)
            .min((room.height - PAD * 2.) / shape.height)
            .max(0.);
        let output = Size::new(shape.width * fit, shape.height * fit);
        let behind = self.render_backdrop(output, cx);
        let state = &self.state;
        let edit = state.edit();
        let on = has_backdrop(&edit.backdrop);
        let frame = video_frame(video, output, frame_padding(edit));
        let shorter = frame.width.min(frame.height);
        let corners = if on {
            length(edit.backdrop.radius.clamp(0., 0.5) * shorter)
        } else {
            px(0.)
        };
        // A chosen zoom shows whole, to aim it.
        let aiming = state.selected_zoom().filter(|_| !self.playing).copied();
        let view = if aiming.is_some() {
            WHOLE
        } else {
            viewport(&edit.zooms, state.time)
        };
        let shadow = (on && edit.backdrop.shadow > 0.).then(|| {
            let side = output.shorter();
            BoxShadow {
                color: gpui::black().opacity((edit.backdrop.shadow * SHADOW_ALPHA) as f32),
                offset: point(px(0.), length(side * SHADOW_DROP)),
                // Half of the one of CSS.
                blur_radius: length(side * SHADOW_BLUR / 2.),
                spread_radius: px(0.),
                inset: false,
            }
        });
        let pictures = self.video.update(cx, |video, _| video.pictures());
        let at = self.frame.clone();
        let screen = canvas(
            move |bounds, _, _| at.set(bounds),
            move |bounds, (), window, _| {
                pictures.paint(bounds, zoomed(bounds, view), corners, window);
            },
        )
        .size_full();
        let edit = self.state.edit();
        let framed = || {
            div()
                .absolute()
                .left(length(frame.x))
                .top(length(frame.y))
                .w(length(frame.width))
                .h(length(frame.height))
        };
        let area = Size::new(frame.width, frame.height);
        let picture = framed()
            .id("video-frame")
            .debug_selector(|| "video-frame".into())
            .a11y_group(gpui::Role::Video, tr("Recording"))
            .overflow_hidden()
            .child(screen)
            .when(aiming.is_none(), |frame| {
                frame.on_click(cx.listener(|this, _, _, cx| this.toggle(cx)))
            })
            .when(edit.show_clicks, |frame| {
                frame.children(self.render_clicks(view, area))
            })
            .when(!edit.camera_hidden, |frame| {
                frame.children(self.render_camera(area, window, cx))
            })
            .when(edit.show_keys, |frame| {
                frame.children(self.render_keys(area))
            })
            .when_some(aiming, |frame, zoom| {
                frame.child(self.render_aim(aimed(&zoom, 1. / zoom.scale.max(1.)), cx))
            });
        div()
            .id("video-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(theme(window).layer_2)
            .child(
                div()
                    .debug_selector(|| "video-output".into())
                    .relative()
                    .flex_shrink_0()
                    .w(length(output.width))
                    .h(length(output.height))
                    .overflow_hidden()
                    .when(behind.is_none(), |view| view.bg(gpui::black()))
                    .children(behind)
                    .children(shadow.map(|shadow| {
                        framed()
                            .rounded(corners)
                            .bg(gpui::black())
                            .shadow(vec![shadow])
                    }))
                    .child(picture),
            )
            .when(self.broken, |stage| {
                let why = tr("This capture could not be opened.");
                stage.child(
                    div()
                        .id("video-broken")
                        .debug_selector(|| "video-broken".into())
                        .a11y_status(why.clone(), true)
                        .absolute()
                        .px_3()
                        .py_1()
                        .bg(theme(window).danger_bg)
                        .text_color(theme(window).danger)
                        .child(why),
                )
            })
    }

    /// A ring where each click was, following the zoom.
    fn render_clicks(&self, view: Rect, area: Size) -> Vec<Div> {
        let side = area.shorter();
        let line = (RING_LINE * side).max(1.);
        clicks_at(&self.state.project.clicks, self.state.time)
            .flat_map(|(click, progress)| {
                let x = (click.x - view.x) / view.width * area.width;
                let y = (click.y - view.y) / view.height * area.height;
                let radius = click_radius(progress) * side;
                let alpha = RING_ALPHA * (1. - progress);
                let ring = |thick: f64, color: gpui::Hsla, alpha: f64| {
                    let outer = radius + thick / 2.;
                    div()
                        .absolute()
                        .left(length(x - outer))
                        .top(length(y - outer))
                        .size(length(outer * 2.))
                        .rounded_full()
                        .border(length(thick))
                        .border_color(color.opacity(alpha as f32))
                };
                [
                    ring(2. * line, gpui::black(), alpha * RING_EDGE),
                    ring(line, gpui::white(), alpha),
                ]
            })
            .collect()
    }

    fn render_keys(&self, area: Size) -> Option<Div> {
        let (keys, alpha) = keys_at(&self.state.project.keys, self.state.time)?;
        let side = area.shorter();
        let letters = KEYS_SIZE * side;
        Some(
            div()
                .absolute()
                .left_0()
                .w_full()
                .bottom(length(KEYS_BELOW * side))
                .flex()
                .justify_center()
                .child(
                    div()
                        .debug_selector(|| "video-keys".into())
                        .p(length(KEYS_PADDING * letters))
                        .rounded(length(KEYS_RADIUS * letters))
                        .text_size(length(letters))
                        .line_height(length(letters))
                        .text_color(gpui::white())
                        .bg(gpui::black().opacity(KEYS_ALPHA as f32))
                        .opacity(alpha as f32)
                        .child(keys.join(" ")),
                ),
        )
    }

    fn camera_place(&self) -> Option<CameraPlace> {
        let state = &self.state;
        camera_at(&state.project.camera_moves, state.edit().camera, state.time)
    }

    /// The camera where the export draws it: drag it to move or resize it.
    fn render_camera(
        &self,
        area: Size,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let camera = self.camera.clone()?;
        let place = self.camera_place()?;
        let pictures = camera.update(cx, |camera, _| camera.pictures());
        let shorter = (place.width * area.width).min(place.height * area.height);
        let corners = length(place.radius * shorter);
        let ring = theme(window).ring;
        let label: SharedString = tr("Camera. Drag it, or use the arrow keys, to move it.");
        let grab = |resizes: bool| {
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.pause(cx);
                if let Some(place) = this.camera_place() {
                    this.grab = Some(Grab::Camera {
                        place,
                        from: event.position,
                        resizes,
                    });
                }
            })
        };
        let hovered = SharedString::from("video-camera");
        Some(
            placed(Rect::new(place.x, place.y, place.width, place.height))
                .id("video-camera-place")
                .group(hovered.clone())
                .child(
                    div()
                        .id("video-camera")
                        .debug_selector(|| "video-camera".into())
                        .a11y_button(label)
                        .tab_index(0)
                        .size_full()
                        .rounded(corners)
                        .border_2()
                        .border_color(gpui::transparent_black())
                        .focus_visible(|view| view.border_color(ring))
                        .cursor_grab()
                        .on_mouse_down(MouseButton::Left, grab(false))
                        // The one of the picture would play it.
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .on_key_down(cx.listener(Self::camera_key))
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, (), window, _| {
                                    // Under its own outline.
                                    let bounds = bounds.dilate(px(2.));
                                    let shape = pictures.shape().unwrap_or(1.);
                                    pictures.paint(bounds, cover(bounds, shape), corners, window);
                                },
                            )
                            .size_full(),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "video-camera-corner".into())
                        .absolute()
                        .right(px(-6.))
                        .bottom(px(-6.))
                        .size_3()
                        .rounded_full()
                        .bg(theme(window).background)
                        .border_2()
                        .border_color(ring)
                        .cursor_nwse_resize()
                        .opacity(0.)
                        .group_hover(hovered, |view| view.opacity(1.))
                        .on_mouse_down(MouseButton::Left, grab(true)),
                ),
        )
    }

    fn camera_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let held = event.keystroke.modifiers;
        let step = if held.shift { 0.05 } else { 0.01 };
        let (dx, dy) = match event.keystroke.key.as_str() {
            "left" => (-step, 0.),
            "right" => (step, 0.),
            "up" => (0., -step),
            "down" => (0., step),
            _ => return,
        };
        if let Some(place) = self.camera_place() {
            self.change(cx, |state| {
                state.apply(|edit| edit.camera = Some(move_camera(place, dx, dy)));
            });
        }
        cx.stop_propagation();
    }

    pub(super) fn move_camera(
        &mut self,
        place: CameraPlace,
        by: Point<Pixels>,
        resizes: bool,
        cx: &mut Context<Self>,
    ) {
        let frame = self.frame.get();
        if frame.size.width <= px(0.) || frame.size.height <= px(0.) {
            return;
        }
        let dx = f64::from(by.x / frame.size.width);
        let dy = f64::from(by.y / frame.size.height);
        let size = self.state.size();
        let place = if resizes {
            // The centre stays put, so a corner moves half as much as it grows.
            let by = dy.max(dx * (size.width / size.height));
            resize_camera(place, size, place.height + 2. * by)
        } else {
            move_camera(place, dx, dy)
        };
        self.change(cx, |state| state.preview(|edit| edit.camera = Some(place)));
    }

    /// Chooses where the zoom closes in.
    pub(super) fn aim(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let frame = self.frame.get();
        if frame.size.width <= px(0.) || frame.size.height <= px(0.) {
            return;
        }
        let at = at - frame.origin;
        let x = f64::from((at.x / frame.size.width).clamp(0., 1.));
        let y = f64::from((at.y / frame.size.height).clamp(0., 1.));
        self.change(cx, |state| {
            state.change_zoom(|zoom| (zoom.x, zoom.y) = (x, y));
        });
    }

    /// What a zoom closes in on, with the rest darker.
    fn render_aim(&self, zoom: Rect, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (right, bottom) = (zoom.x + zoom.width, zoom.y + zoom.height);
        let dark = [
            Rect::new(0., 0., 1., zoom.y),
            Rect::new(0., bottom, 1., 1. - bottom),
            Rect::new(0., zoom.y, zoom.x, zoom.height),
            Rect::new(right, zoom.y, 1. - right, zoom.height),
        ];
        div()
            .debug_selector(|| "video-aim".into())
            .absolute()
            .inset_0()
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.grab = Some(Grab::Aim);
                    this.aim(event.position, cx);
                }),
            )
            .children(dark.map(|place| placed(place).bg(gpui::black().opacity(0.45))))
            .child(
                placed(zoom)
                    .rounded_sm()
                    .border_2()
                    .border_color(gpui::white()),
            )
    }
}
