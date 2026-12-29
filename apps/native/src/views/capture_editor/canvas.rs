use std::sync::Arc;

use anlg_capture_editor::{
    Button, CROP_DIM, Cursor, Editor, HANDLE_PT, Layer, Point as At, Rect, SELECTION, View,
    render_backdrop,
};
use gpui::{
    BorderStyle, Bounds, BoxShadow, Context, Corners, CursorStyle, Entity, Hitbox, HitboxBehavior,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point,
    RenderImage, Window, canvas, div, fill, point, prelude::*, px, size,
};

use super::{CaptureEditor, panel::to_hsla, picture::to_render};
use crate::ui::theme::SANS;

#[derive(Clone)]
struct Drawn {
    layer: Layer,
    image: Arc<RenderImage>,
}

/// The last state whose layers are all drawn. It stays on screen until those of
/// a newer one are, so nothing shows half changed.
#[derive(Clone)]
pub(super) struct Shown {
    region: Rect,
    kept: Rect,
    corner: f64,
    cropping: bool,
    view: View,
    backdrop: Option<Drawn>,
    marks: Option<Drawn>,
}

impl Shown {
    /// The place of the document as it is now, unless its size is changing.
    fn is_place_of(&self, editor: &Editor) -> bool {
        self.region == editor.region() && self.cropping == editor.is_cropping()
    }

    fn images(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        [&self.backdrop, &self.marks]
            .into_iter()
            .flatten()
            .map(|drawn| &drawn.image)
    }
}

impl CaptureEditor {
    /// Starts drawing what changed since the last time. One drawing runs at a
    /// time, and the next one is of the newest state.
    fn draw(&mut self, density: f64, cx: &mut Context<Self>) {
        if self.drawing.is_some() {
            return;
        }
        let editor = &self.editor;
        let (doc, cropping) = (editor.doc().clone(), editor.is_cropping());
        let kept = if cropping { doc.bounds() } else { doc.kept() };
        let next = Shown {
            region: editor.region(),
            kept,
            corner: if cropping {
                0.
            } else {
                doc.backdrop.corner(kept)
            },
            cropping,
            view: editor.view(),
            backdrop: None,
            marks: None,
        };
        let marks = editor
            .marks_layer(density)
            .filter(|layer| !layer.doc.marks.is_empty());
        let backdrop = editor.backdrop_layer(density);
        let picture = match doc.backdrop.image.as_deref().filter(|_| !cropping) {
            Some(path) => match self
                .panel
                .update(cx, |panel, cx| panel.read_picture(path, cx))
            {
                Some(picture) => picture,
                None => return,
            },
            None => None,
        };

        let before = self.shown.as_ref();
        let same_marks = before
            .and_then(|shown| shown.marks.clone())
            .filter(|drawn| Some(&drawn.layer) == marks.as_ref());
        let same_backdrop = before
            .and_then(|shown| shown.backdrop.clone())
            .filter(|drawn| {
                backdrop
                    .as_ref()
                    .is_some_and(|layer| drawn.layer.has_backdrop_of(layer))
            });
        let marks = marks.filter(|_| same_marks.is_none());
        let backdrop = backdrop.filter(|_| same_backdrop.is_none());
        let next = Shown {
            backdrop: same_backdrop,
            marks: same_marks,
            ..next
        };
        if marks.is_none() && backdrop.is_none() {
            self.show(next);
            return;
        }
        let renderer = self.renderer.clone();
        let work = cx.background_spawn(async move {
            let marks = marks.map(|layer| Drawn {
                image: to_render(renderer.render_marks(&layer)),
                layer,
            });
            let backdrop = backdrop.map(|layer| Drawn {
                image: to_render(render_backdrop(&layer, picture.as_deref())),
                layer,
            });
            (marks, backdrop)
        });
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let (marks, backdrop) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.drawing = None;
                this.show(Shown {
                    marks: marks.or(next.marks),
                    backdrop: backdrop.or(next.backdrop),
                    ..next
                });
                cx.notify();
            });
        }));
    }

    fn show(&mut self, next: Shown) {
        if let Some(before) = self.shown.replace(next.clone()) {
            let gone = before
                .images()
                .filter(|image| !next.images().any(|kept| Arc::ptr_eq(kept, image)));
            self.gone.extend(gone.cloned());
        }
    }

    pub(super) fn render_canvas(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let density = f64::from(window.scale_factor());
        self.draw(density, cx);
        let entity = cx.entity();
        let scene = self
            .shown
            .clone()
            .map(|shown| Scene::new(shown, &self.editor));
        let gone = std::mem::take(&mut self.gone);
        let width = self.editor.doc().width;
        let picture = scene
            .as_ref()
            .map(|scene| self.sizes.for_width(width * scene.view.zoom * density));
        let whole = self.editor.doc().bounds();
        let cursor = cursor(self.editor.cursor());
        let dragging = self.editor.is_dragging();
        div()
            .debug_selector(|| "capture-canvas".into())
            .absolute()
            .inset_0()
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        if let (Some(scene), Some(picture)) = (scene, picture) {
                            window.with_content_mask(
                                Some(gpui::ContentMask { bounds }),
                                |window| {
                                    scene.paint(bounds.origin, whole, picture, window);
                                },
                            );
                        }
                        // After what takes their place, so that this never shows
                        // without either.
                        for image in gone {
                            let _ = window.drop_image(image);
                        }
                        if dragging {
                            window.set_window_cursor_style(cursor);
                        } else {
                            window.set_cursor_style(cursor, &hitbox);
                        }
                        follow_pointer(entity, hitbox, window);
                    },
                )
                .size_full(),
            )
    }

    /// The input over the text being typed. The canvas shows the text itself,
    /// outlined as it will be saved.
    pub(super) fn render_text(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let input = &self.input.as_ref()?.0;
        let edit = self.editor.text_edit()?;
        let text = self.editor.text_box()?;
        let color = to_hsla(edit.style.color);
        input.update(cx, |input, _| {
            input.set_ink(gpui::transparent_black(), color);
        });
        let Rect {
            x,
            y,
            width,
            height,
        } = text.bounds;
        let at = |value: f64| px(value as f32);
        Some(
            div()
                .debug_selector(|| "capture-text".into())
                .absolute()
                .left(at(x - 5.))
                .top(at(y - 5.))
                .p_1()
                .border_1()
                .border_dashed()
                .border_color(to_hsla(SELECTION))
                .occlude()
                .cursor_text()
                .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        // A little wider, or a rounding could wrap the line.
                        .w(at(width * 1.02 + 2.))
                        .h(at(height))
                        .font_family(self.text_family.clone())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_size(at(text.font_px))
                        .line_height(at(text.line_height))
                        .child(input.clone()),
                ),
        )
    }
}

/// The font that GPUI finds for the one the marks are drawn with.
pub(super) fn text_family(drawn: Option<String>) -> gpui::SharedString {
    if cfg!(target_os = "macos") {
        return ".SystemUIFont".into();
    }
    drawn.map_or(SANS.into(), Into::into)
}

fn cursor(cursor: Cursor) -> CursorStyle {
    match cursor {
        Cursor::Default => CursorStyle::Arrow,
        Cursor::Text => CursorStyle::IBeam,
        Cursor::Crosshair => CursorStyle::Crosshair,
        // GPUI has no cursor for moving.
        Cursor::Move | Cursor::Grab => CursorStyle::OpenHand,
        Cursor::Grabbing => CursorStyle::ClosedHand,
        Cursor::ResizeNwSe => CursorStyle::ResizeUpLeftDownRight,
        Cursor::ResizeNeSw => CursorStyle::ResizeUpRightDownLeft,
        Cursor::ResizeNs => CursorStyle::ResizeUpDown,
        Cursor::ResizeEw => CursorStyle::ResizeLeftRight,
    }
}

/// Presses over the canvas, and moves anywhere while a button is held.
fn follow_pointer(editor: Entity<CaptureEditor>, hitbox: Hitbox, window: &mut Window) {
    let origin = hitbox.bounds.origin;
    let at = move |position: Point<Pixels>| {
        let from = position - origin;
        At::new(from.x.into(), from.y.into())
    };
    let (moved, released) = (editor.clone(), editor.clone());
    let over = hitbox.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        let button = match event.button {
            MouseButton::Left => Button::Left,
            MouseButton::Middle => Button::Middle,
            MouseButton::Right => Button::Right,
            MouseButton::Navigate(_) => return,
        };
        if !phase.bubble() || !over.is_hovered(window) {
            return;
        }
        // The text input takes the focus from this very press.
        window.prevent_default();
        let at = at(event.position);
        editor.update(cx, |this, cx| {
            let typing = this.editor.text_edit().is_some();
            if !typing {
                window.focus(&this.focus, cx);
            }
            this.change(window, cx, |editor| editor.pointer_down(at, button));
        });
    });
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        let at = at(event.position);
        let shift = event.modifiers.shift;
        let over = hitbox.is_hovered(window);
        moved.update(cx, |this, cx| {
            if over || this.editor.is_dragging() {
                this.change(window, cx, |editor| editor.pointer_move(at, shift));
            }
        });
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if !phase.capture() {
            return;
        }
        let at = at(event.position);
        let twice = event.button == MouseButton::Left && event.click_count == 2;
        released.update(cx, |this, cx| {
            if !this.editor.is_dragging() {
                return;
            }
            this.change(window, cx, |editor| {
                let released = editor.pointer_up();
                released | (twice && editor.double_click(at))
            });
        });
    });
}

/// What the canvas shows, and what goes over it.
struct Scene {
    shown: Shown,
    view: View,
    unit: f64,
    selection: Option<anlg_capture_editor::Selection>,
    /// The crop being chosen.
    crop: Option<Option<Rect>>,
}

impl Scene {
    fn new(shown: Shown, editor: &Editor) -> Self {
        let current = shown.is_place_of(editor);
        Self {
            view: if current { editor.view() } else { shown.view },
            unit: editor.unit(),
            selection: editor.selection().filter(|_| current),
            crop: (current && shown.cropping).then(|| editor.crop_draft()),
            shown,
        }
    }

    fn paint(
        &self,
        origin: Point<Pixels>,
        whole: Rect,
        picture: Arc<RenderImage>,
        window: &mut Window,
    ) {
        let place = |rect: Rect| {
            let rect = self.view.rect_to_stage(rect);
            Bounds::new(
                origin + point(px(rect.x as f32), px(rect.y as f32)),
                size(px(rect.width as f32), px(rect.height as f32)),
            )
        };
        let shown = &self.shown;
        let region = place(shown.region);
        window.paint_drop_shadows(
            region,
            Corners::default(),
            0.,
            &[BoxShadow {
                color: gpui::rgba(0x00000040).into(),
                offset: point(px(0.), px(2.)),
                blur_radius: px(12.),
                spread_radius: px(0.),
                inset: false,
            }],
        );
        window.paint_quad(fill(region, gpui::white()));
        let mut image = |bounds, all, corner: f64, image| {
            let corners = Corners::all(px((corner * self.view.zoom) as f32));
            if let Err(error) = window.paint_image(bounds, all, corners, image, 0, false) {
                tracing::error!(%error, "could not draw the capture");
            }
        };
        if let Some(backdrop) = &shown.backdrop {
            let at = place(backdrop.layer.region);
            image(at, at, 0., backdrop.image.clone());
        }
        image(place(shown.kept), place(whole), shown.corner, picture);
        if let Some(marks) = &shown.marks {
            let at = place(marks.layer.region);
            image(at, at, 0., marks.image.clone());
        }

        let unit = px((self.unit * self.view.zoom) as f32);
        if let Some(selection) = &self.selection {
            if let Some(outline) = selection.outline {
                dashes(place(outline), unit, window);
            }
            self.handles(&selection.handles, origin, unit, window);
        }
        if let Some(crop) = self.crop {
            let dim = gpui::black().opacity(CROP_DIM);
            let all = place(whole);
            let Some(crop) = crop else {
                window.paint_quad(fill(all, dim));
                return;
            };
            let hole = place(crop);
            for side in [
                Bounds::from_corners(all.origin, point(all.right(), hole.top())),
                Bounds::from_corners(point(all.left(), hole.bottom()), all.bottom_right()),
                Bounds::from_corners(
                    point(all.left(), hole.top()),
                    point(hole.left(), hole.bottom()),
                ),
                Bounds::from_corners(
                    point(hole.right(), hole.top()),
                    point(all.right(), hole.bottom()),
                ),
            ] {
                window.paint_quad(fill(side, dim));
            }
            window.paint_quad(gpui::quad(
                hole.dilate(unit / 2.),
                px(0.),
                gpui::transparent_black(),
                unit,
                gpui::white(),
                BorderStyle::Solid,
            ));
            let handles: Vec<_> = crop.handles().into_iter().map(|(_, at)| at).collect();
            self.handles(&handles, origin, unit, window);
        }
    }

    fn handles(&self, handles: &[At], origin: Point<Pixels>, unit: Pixels, window: &mut Window) {
        let line = unit * 1.25;
        let side = unit * HANDLE_PT as f32 + line;
        for handle in handles {
            let at = self.view.to_stage(*handle);
            let center = origin + point(px(at.x as f32), px(at.y as f32));
            window.paint_quad(gpui::quad(
                Bounds::centered_at(center, size(side, side)),
                px(0.),
                gpui::white(),
                line,
                to_hsla(SELECTION),
                BorderStyle::Solid,
            ));
        }
    }
}

fn dashes(bounds: Bounds<Pixels>, unit: Pixels, window: &mut Window) {
    let mut path = PathBuilder::stroke(unit).dash_array(&[unit * 4., unit * 3.]);
    path.move_to(bounds.origin);
    path.line_to(bounds.top_right());
    path.line_to(bounds.bottom_right());
    path.line_to(bounds.bottom_left());
    path.line_to(bounds.origin);
    match path.build() {
        Ok(path) => window.paint_path(path, to_hsla(SELECTION)),
        Err(error) => tracing::error!(%error, "could not draw the selection"),
    }
}
