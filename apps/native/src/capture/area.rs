//! Choosing an area of the frozen screen on Linux, to capture it. Enter, or a
//! click before there is one, takes it or the whole screen, Space a window that
//! is picked in the desktop's dialog, and Escape cancels.

use std::{rc::Rc, sync::Arc};

use anlg_capture_editor::{
    Handle, Point, Rect, Stage,
    area::{is_click, to_picture},
    handle_at,
};
use anlg_capture_engine::AreaChoice;
use gpui::{
    Context, CursorStyle, FocusHandle, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Render, RenderImage, SharedString, Window, black, div,
    img, prelude::*, px, white,
};

use crate::{
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS},
        theme::{SANS, radius},
    },
};

/// How near a handle the pointer takes it.
const GRIP: f64 = 8.;
const HANDLE: f32 = 10.;
/// How dark it is outside the area.
const DIM: f32 = 0.45;

pub type Answer = Rc<dyn Fn(AreaChoice)>;

/// The frozen screen.
pub struct Frame {
    /// What is on this selector's monitor.
    pub picture: Arc<RenderImage>,
    /// Which part of the whole picture that is.
    pub region: Rect,
    pub hint: SharedString,
}

enum Drag {
    New(Point),
    Move(Point, Rect),
    Resize(Handle, Rect),
}

pub struct Area {
    frame: Option<Frame>,
    drag: Option<Drag>,
    rect: Option<Rect>,
    /// Whether there was an area when the pointer went down.
    drawn_before: bool,
    cursor: CursorStyle,
    answered: bool,
    answer: Answer,
    focus: FocusHandle,
}

impl Area {
    pub fn new(answer: Answer, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            frame: None,
            drag: None,
            rect: None,
            drawn_before: false,
            cursor: CursorStyle::Crosshair,
            answered: false,
            answer,
            focus,
        }
    }

    /// Shows the frozen screen, which came after the window. None cancels.
    pub fn show(&mut self, frame: Option<Frame>, cx: &mut Context<Self>) {
        if frame.is_none() {
            self.answer(AreaChoice::Cancel);
        }
        self.frame = frame;
        cx.notify();
    }

    fn answer(&mut self, choice: AreaChoice) {
        if !std::mem::replace(&mut self.answered, true) {
            (self.answer)(choice);
        }
    }

    /// The area in the pixels of the frozen screen.
    fn picked(&self, window: &Window) -> Option<Rect> {
        Some(to_picture(
            self.rect?,
            self.frame.as_ref()?.region,
            view(window),
        ))
    }

    fn capture(&mut self, window: &Window) {
        self.answer(match self.picked(window) {
            Some(area) => AreaChoice::Area {
                x: area.x as u32,
                y: area.y as u32,
                width: area.width as u32,
                height: area.height as u32,
            },
            None => AreaChoice::Whole,
        });
    }

    fn grip_at(&self, at: Point) -> Option<Handle> {
        handle_at(&self.rect?.handles(), at, GRIP)
    }

    fn press(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = place(event.position);
        self.drawn_before = self.rect.is_some();
        self.drag = Some(match (self.grip_at(at), self.rect) {
            (Some(handle), Some(rect)) => Drag::Resize(handle, rect),
            (None, Some(rect)) if rect.contains(at) => Drag::Move(at, rect),
            _ => Drag::New(at),
        });
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = place(event.position);
        self.rect = match self.drag {
            Some(Drag::New(from)) => Some(Rect::between(from, at)),
            Some(Drag::Resize(handle, base)) => Some(base.resized(handle, at)),
            Some(Drag::Move(from, base)) => {
                let view = view(window);
                Some(base.moved_within(at.x - from.x, at.y - from.y, view.width, view.height))
            }
            None => {
                let cursor = match self.grip_at(at) {
                    Some(handle) => cursor(handle),
                    None if self.rect.is_some_and(|rect| rect.contains(at)) => {
                        CursorStyle::OpenHand
                    }
                    None => CursorStyle::Crosshair,
                };
                if self.cursor != cursor {
                    self.cursor = cursor;
                    cx.notify();
                }
                return;
            }
        };
        cx.notify();
    }

    fn release(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        cx.notify();
        let Drag::New(from) = drag else {
            return;
        };
        let drawn = Rect::between(from, place(event.position));
        if !is_click(drawn) {
            self.rect = Some(drawn);
        } else if self.drawn_before {
            // A click outside an area only lets go of it.
            self.rect = None;
        } else {
            self.answer(AreaChoice::Whole);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.answer(AreaChoice::Cancel),
            "enter" => self.capture(window),
            "space" => self.answer(AreaChoice::Window),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_area(&self, rect: Rect, picked: Option<Rect>) -> impl IntoElement + use<> {
        let points = |value: f64| px(value as f32);
        let handles = if self.drag.is_some() {
            Vec::new()
        } else {
            rect.handles()
        };
        div()
            .absolute()
            .left(points(rect.x))
            .top(points(rect.y))
            .w(points(rect.width))
            .h(points(rect.height))
            .child(
                div()
                    .absolute()
                    .top(px(-1.))
                    .left(px(-1.))
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .border_1()
                    .border_color(white()),
            )
            .children(handles.into_iter().map(|(_, at)| {
                div()
                    .absolute()
                    .left(points(at.x - rect.x) - px(HANDLE / 2.))
                    .top(points(at.y - rect.y) - px(HANDLE / 2.))
                    .size(px(HANDLE))
                    .rounded(radius::FULL)
                    .border_1()
                    .border_color(black().opacity(0.4))
                    .bg(white())
            }))
            .children(picked.map(|picked| {
                div()
                    .absolute()
                    .left_0()
                    .bottom(px(-28.))
                    .px_1p5()
                    .py_0p5()
                    .rounded(radius::SM)
                    .bg(black().opacity(0.75))
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .whitespace_nowrap()
                    .text_color(white())
                    .child(format!("{} × {}", picked.width, picked.height))
            }))
    }

    fn render_choices(&self, hint: SharedString, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, label: SharedString| {
            div()
                .debug_selector(|| id.into())
                .id(id)
                .a11y_button(label.clone())
                .px_4()
                .py_1p5()
                .rounded(radius::FULL)
                .bg(black().opacity(0.75))
                .hover(|view| view.bg(black().opacity(0.9)))
                .cursor_pointer()
                .text_size(TEXT)
                .line_height(px(20.))
                .child(label)
        };
        let whole = if self.rect.is_some() {
            tr("Record this area")
        } else {
            tr("Record whole screen")
        };
        div()
            .absolute()
            .top_6()
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .text_color(white())
            .child(
                div()
                    .px_4()
                    .py_2()
                    .rounded(radius::FULL)
                    .bg(black().opacity(0.75))
                    .text_size(TEXT)
                    .line_height(px(20.))
                    .child(hint),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    // They work without starting a drag.
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        button("area-take", whole)
                            .on_click(cx.listener(|this, _, window, _| this.capture(window))),
                    )
                    .child(
                        button("area-window", tr("Pick a window"))
                            .on_click(cx.listener(|this, _, _, _| this.answer(AreaChoice::Window))),
                    )
                    .child(
                        button("area-cancel", tr("Cancel"))
                            .on_click(cx.listener(|this, _, _, _| this.answer(AreaChoice::Cancel))),
                    ),
            )
    }
}

fn place(position: gpui::Point<Pixels>) -> Point {
    Point::new(f32::from(position.x).into(), f32::from(position.y).into())
}

fn view(window: &Window) -> Stage {
    let size = window.viewport_size();
    Stage {
        width: f32::from(size.width).into(),
        height: f32::from(size.height).into(),
    }
}

fn cursor(handle: Handle) -> CursorStyle {
    match handle {
        Handle::Nw | Handle::Se => CursorStyle::ResizeUpLeftDownRight,
        Handle::Ne | Handle::Sw => CursorStyle::ResizeUpRightDownLeft,
        Handle::N | Handle::S => CursorStyle::ResizeUpDown,
        Handle::E | Handle::W => CursorStyle::ResizeLeftRight,
        Handle::From | Handle::To => CursorStyle::Crosshair,
    }
}

/// All of the window but the area.
fn around(rect: Option<Rect>, view: Stage) -> Vec<Rect> {
    let Some(area) = rect else {
        return vec![Rect::new(0., 0., view.width, view.height)];
    };
    let (left, right) = (area.x.max(0.), area.right().min(view.width));
    let (top, bottom) = (area.y.max(0.), area.bottom().min(view.height));
    [
        Rect::new(0., 0., view.width, top),
        Rect::new(0., bottom, view.width, view.height - bottom),
        Rect::new(0., top, left, bottom - top),
        Rect::new(right, top, view.width - right, bottom - top),
    ]
    .into_iter()
    .filter(|part| part.width > 0. && part.height > 0.)
    .collect()
}

impl Render for Area {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = view(window);
        let points = |value: f64| px(value as f32);
        let whole = div()
            .id("capture-area")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(black())
            .font_family(SANS)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        let Some(frame) = &self.frame else {
            return whole;
        };
        let placed = |rect: Rect| {
            div()
                .absolute()
                .left(points(rect.x))
                .top(points(rect.y))
                .w(points(rect.width))
                .h(points(rect.height))
        };
        whole
            .cursor(self.cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .child(
                img(frame.picture.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            )
            .children(
                around(self.rect, view)
                    .into_iter()
                    .map(|part| placed(part).bg(black().opacity(DIM))),
            )
            .children(
                self.rect
                    .map(|rect| self.render_area(rect, self.picked(window))),
            )
            .child(self.render_choices(frame.hint.clone(), cx))
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, time::Duration};

    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, size};
    use image::RgbaImage;

    use super::*;

    type Answers = Rc<RefCell<Vec<AreaChoice>>>;

    /// A selector on the right of two monitors, whose pixels are twice as many.
    fn open(cx: &mut TestAppContext) -> (Answers, &mut VisualTestContext) {
        let answers = Answers::default();
        let given = answers.clone();
        cx.update(|cx| crate::ui::theme::load_fonts(cx).unwrap());
        let (area, cx) = cx.add_window_view(|window, cx| {
            Area::new(
                Rc::new(move |choice| given.borrow_mut().push(choice)),
                window,
                cx,
            )
        });
        cx.simulate_resize(size(px(800.), px(500.)));
        let frame = Frame {
            picture: Arc::new(RenderImage::new(vec![image::Frame::new(RgbaImage::new(
                4, 2,
            ))])),
            region: Rect::new(800., 0., 1_600., 1_000.),
            hint: "Drag".into(),
        };
        area.update(cx, |area, cx| area.show(Some(frame), cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(1));
        (answers, cx)
    }

    fn drag(cx: &mut VisualTestContext, from: (f32, f32), to: (f32, f32)) {
        let at = |(x, y)| point(px(x), px(y));
        cx.simulate_mouse_move(at(from), None, Modifiers::none());
        cx.simulate_mouse_down(at(from), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(to), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at(to), MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn an_area_is_drawn_moved_resized_and_taken_in_the_pixels_of_the_screen(
        cx: &mut TestAppContext,
    ) {
        let (answers, cx) = open(cx);
        drag(cx, (100., 200.), (300., 300.));
        // Its middle moves it, and a corner makes it larger.
        drag(cx, (200., 250.), (210., 260.));
        drag(cx, (310., 310.), (360., 330.));
        assert!(answers.borrow().is_empty());
        cx.simulate_keystrokes("enter");
        cx.simulate_keystrokes("escape");
        let expected = AreaChoice::Area {
            x: 800 + 220,
            y: 420,
            width: 500,
            height: 240,
        };
        assert_eq!(*answers.borrow(), [expected]);
    }

    #[gpui::test]
    fn a_click_lets_go_of_the_area_and_then_takes_the_whole_screen(cx: &mut TestAppContext) {
        let (answers, cx) = open(cx);
        drag(cx, (100., 200.), (300., 300.));
        cx.simulate_click(point(px(600.), px(400.)), Modifiers::none());
        assert!(answers.borrow().is_empty());
        cx.simulate_click(point(px(600.), px(400.)), Modifiers::none());
        assert_eq!(*answers.borrow(), [AreaChoice::Whole]);
    }

    #[gpui::test]
    fn the_keys_and_the_buttons_answer_too(cx: &mut TestAppContext) {
        let (answers, cx) = open(cx);
        cx.simulate_keystrokes("space");
        assert_eq!(*answers.borrow(), [AreaChoice::Window]);
        let (answers, cx) = open(cx);
        let cancel = cx.debug_bounds("area-cancel").unwrap().center();
        cx.simulate_click(cancel, Modifiers::none());
        assert_eq!(*answers.borrow(), [AreaChoice::Cancel]);
    }
}
