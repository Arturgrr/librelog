use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use anlg_capture_editor::Tool;
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, Task, TestAppContext, VisualTestContext, point,
    px, size,
};
use image::{Rgba, RgbaImage};

use super::{CaptureEditor, EditorWindow, Output, Source};
use crate::ui::theme::load_fonts;

const RED: Rgba<u8> = Rgba([255, 59, 48, 255]);
const WHITE: Rgba<u8> = Rgba([255; 4]);
const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

/// What the caller was asked to do.
#[derive(Debug)]
enum Asked {
    Copy(RgbaImage, bool),
    Save(RgbaImage),
    SaveAs(RgbaImage, PathBuf),
    Open,
}

struct Test<'a> {
    asked: Rc<RefCell<Vec<Asked>>>,
    editor: Entity<CaptureEditor>,
    cx: &'a mut VisualTestContext,
    folder: tempfile::TempDir,
}

/// Opens a white picture of 400 by 300, shown at its size.
fn open(cx: &mut TestAppContext, close_after_copy: bool) -> Test<'_> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Shot.png");
    RgbaImage::from_pixel(400, 300, WHITE).save(&path).unwrap();
    cx.update(|cx| load_fonts(cx).unwrap());
    let asked = Rc::<RefCell<Vec<Asked>>>::default();
    let heard = asked.clone();
    let source = Source {
        path,
        scale: 1.,
        close_after_copy,
    };
    let (view, cx) = cx.add_window_view(|window, cx| {
        let read = |png: Vec<u8>| image::load_from_memory(&png).unwrap().into_rgba8();
        let target = Rc::new(move |output: Output, _: &mut gpui::App| {
            heard.borrow_mut().push(match output {
                Output::Copy { picture, edited } => Asked::Copy(picture, edited),
                Output::Save { png } => Asked::Save(read(png)),
                Output::SaveAs { png, to } => Asked::SaveAs(read(png), to),
                Output::Open { .. } => Asked::Open,
            });
            Task::ready(Ok(()))
        });
        EditorWindow::new(source, target, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(960.), px(760.)));
    cx.run_until_parked();
    let editor = view.read_with(cx, |view, _| view.editor().unwrap().clone());
    Test {
        asked,
        editor,
        cx,
        folder,
    }
}

/// The window's point of one of the picture.
fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(280. + x), px(252. + y))
}

impl Test<'_> {
    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.cx.simulate_mouse_down(from, MouseButton::Left, NONE);
        self.cx.simulate_mouse_move(to, MouseButton::Left, NONE);
        self.cx.simulate_mouse_up(to, MouseButton::Left, NONE);
        self.cx.run_until_parked();
    }

    fn click(&mut self, id: &'static str) {
        let bounds = self.cx.debug_bounds(id);
        let center = bounds.unwrap_or_else(|| panic!("no {id}")).center();
        self.cx.simulate_click(center, NONE);
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn marks(&self) -> usize {
        self.editor
            .read_with(self.cx, |this, _| this.editor.doc().marks.len())
    }

    fn save(&mut self) -> RgbaImage {
        self.click("save");
        match self.asked.borrow_mut().pop() {
            Some(Asked::Save(picture)) => picture,
            asked => panic!("asked {asked:?}"),
        }
    }
}

#[gpui::test]
fn draws_moves_and_undoes_a_rectangle(cx: &mut TestAppContext) {
    let mut test = open(cx, false);
    test.keys("r");
    test.drag(at(50., 50.), at(150., 100.));
    let drawn = test.save();
    assert_eq!(drawn.dimensions(), (400, 300));
    assert_eq!(drawn.get_pixel(50, 75), &RED);
    assert_eq!(drawn.get_pixel(100, 75), &WHITE);

    test.click("tool-select");
    test.drag(at(50., 75.), at(250., 175.));
    let moved = test.save();
    assert_eq!(moved.get_pixel(50, 75), &WHITE);
    assert_eq!(moved.get_pixel(250, 175), &RED);
    test.keys("right");
    test.click("undo");
    test.click("undo");
    assert_eq!(test.save(), drawn);
    test.click("undo");
    assert_eq!(test.marks(), 0);
    test.click("redo");
    assert_eq!(test.save(), drawn);
}

#[gpui::test]
fn typing_text_goes_to_the_picture_and_not_to_the_shortcuts(cx: &mut TestAppContext) {
    let mut test = open(cx, false);
    test.keys("t");
    test.cx.simulate_click(at(100., 100.), NONE);
    test.cx.simulate_input("rapaz");
    test.cx.simulate_keystrokes("enter");
    test.cx.simulate_input("r");
    // The colors leave the typing on.
    test.click("color-6");
    test.cx.simulate_input("x");
    test.editor.read_with(test.cx, |this, _| {
        let edit = this.editor.text_edit().unwrap();
        assert_eq!(edit.text, "rapaz\nrx");
        assert_eq!(this.editor.tool(), Tool::Text);
    });
    test.keys("escape");
    test.editor.update_in(test.cx, |this, window, _| {
        assert!(this.input.is_none());
        assert!(this.focus.is_focused(window));
    });
    let written = test.save();
    assert!(written.pixels().any(|pixel| pixel.0 == [0, 0, 0, 255]));

    // A double click writes in it again, and a press outside ends that.
    test.keys("v");
    let place = at(110., 100.);
    test.cx.simulate_click(place, NONE);
    let twice = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::MouseDownEvent {
            position: place,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: place,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
    };
    twice(test.cx);
    test.cx.simulate_input("!");
    test.cx.simulate_click(at(300., 280.), NONE);
    test.keys("v");
    assert_eq!(test.marks(), 1);
    assert_ne!(test.save(), written);
}

#[gpui::test]
fn crops_and_saves_as_another_file(cx: &mut TestAppContext) {
    let mut test = open(cx, false);
    test.keys("c");
    test.drag(at(100., 50.), at(300., 150.));
    test.click("crop-apply");
    let to = test.folder.path().join("Other.png");
    let chosen = to.clone();
    test.keys("ctrl-shift-s");
    test.cx.simulate_new_path_selection(|_| Some(chosen));
    test.cx.run_until_parked();
    match test.asked.borrow_mut().pop() {
        Some(Asked::SaveAs(picture, path)) => {
            assert_eq!(path, to);
            assert_eq!(picture.dimensions(), (200, 100));
        }
        asked => panic!("asked {asked:?}"),
    }
    // Not choosing where is no error, and leaves the change unsaved.
    test.keys("c");
    test.click("crop-reset");
    test.keys("escape ctrl-shift-s");
    test.cx.simulate_new_path_selection(|_| None);
    test.cx.run_until_parked();
    assert!(test.asked.borrow().is_empty());
    test.editor.read_with(test.cx, |this, _| {
        assert!(this.status.is_none());
        assert!(this.editor.is_edited() && !this.editor.is_running());
    });
}

#[gpui::test]
fn asks_before_closing_with_changes_that_no_file_has(cx: &mut TestAppContext) {
    let mut test = open(cx, false);
    test.keys("r");
    test.drag(at(50., 50.), at(150., 100.));
    assert!(!test.cx.simulate_close());
    test.cx.run_until_parked();
    assert!(test.cx.debug_bounds("capture-discard").is_some());
    // The answer that has the focus keeps the changes.
    test.keys("enter");
    test.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    test.cx.run_until_parked();
    assert!(test.cx.debug_bounds("capture-discard").is_none());
    assert_eq!(test.marks(), 1);
    test.save();
    assert!(test.cx.simulate_close());

    test.keys("n");
    test.cx.simulate_click(at(200., 200.), NONE);
    test.keys("ctrl-w");
    test.click("discard");
    assert!(test.cx.windows().is_empty());
}

#[gpui::test]
fn closes_after_copying_when_asked_to(cx: &mut TestAppContext) {
    let mut test = open(cx, true);
    test.keys("n");
    test.cx.simulate_click(at(200., 200.), NONE);
    test.keys("ctrl-e");
    assert!(matches!(test.asked.borrow_mut().pop(), Some(Asked::Open)));
    test.cx.simulate_click(at(300., 200.), NONE);
    test.keys("ctrl-c");
    match test.asked.borrow_mut().pop() {
        Some(Asked::Copy(picture, true)) => {
            assert_eq!(picture.dimensions(), (400, 300));
            assert!(picture.pixels().any(|pixel| pixel == &RED));
        }
        asked => panic!("asked {asked:?}"),
    }
    assert!(test.cx.windows().is_empty());
}

#[gpui::test]
fn a_background_grows_the_picture_and_a_slider_is_one_step(cx: &mut TestAppContext) {
    let mut test = open(cx, false);
    test.click("background");
    test.click("plain-3");
    let framed = test.save();
    assert!(framed.width() > 400);
    assert_eq!(framed.get_pixel(0, 0), &Rgba([0x11, 0x18, 0x27, 255]));

    let track = test.cx.debug_bounds("slider-margin").unwrap();
    test.cx
        .simulate_mouse_down(track.center(), MouseButton::Left, NONE);
    for x in [10., 40., 500.] {
        let to = track.center() + point(px(x), px(0.));
        test.cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    }
    test.cx
        .simulate_mouse_up(track.center(), MouseButton::Left, NONE);
    test.cx.run_until_parked();
    test.editor.read_with(test.cx, |this, _| {
        assert_eq!(this.editor.doc().backdrop.padding, 0.3);
    });
    test.click("undo");
    assert_eq!(test.save(), framed);

    test.click("another-color");
    test.keys("ctrl-a");
    test.cx.simulate_input("#00ff00");
    test.keys("enter");
    assert_eq!(test.save().get_pixel(0, 0), &Rgba([0, 255, 0, 255]));
    test.cx.executor().advance_clock(Duration::from_secs(2));
    test.cx.run_until_parked();
    test.editor
        .read_with(test.cx, |this, _| assert!(this.status.is_none()));
}
