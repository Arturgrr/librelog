use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use anlg_capture_engine::{
    CameraMove, CameraPlace, RecordingOutput, VideoClick, VideoClip, VideoCodec, VideoEdit,
    VideoKeyPress, VideoParts, VideoProject,
};
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
    size,
};

use super::{Tab, VideoEditor, VideoWindow, state::Selection};
use crate::{
    annotate,
    audio::testing::FakeSound,
    capture::{CaptureEntry, CaptureKind, captures, install, testing::FakeOutside},
    recorder,
    store::{Keys, Store},
    ui::theme::load_fonts,
    video::testing::{FakeMovies, Reel},
};

struct Test<'a> {
    movies: FakeMovies,
    desk: FakeOutside,
    editor: Entity<VideoEditor>,
    cx: &'a mut VisualTestContext,
    _folder: tempfile::TempDir,
}

fn click_at(t_ms: u32) -> VideoClick {
    VideoClick {
        t_ms,
        x: 0.2,
        y: 0.3,
    }
}

fn clip(start_ms: f64, end_ms: f64) -> VideoClip {
    VideoClip { start_ms, end_ms }
}

/// Opens a recording of ten seconds, 640 by 400, with a click at its start.
fn open(cx: &mut TestAppContext, change: impl FnOnce(&mut VideoProject)) -> Test<'_> {
    cx.executor().allow_parking();
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let (movies, desk) = (FakeMovies::default(), FakeOutside::default());
    desk.keeps_in(folder.path().join("captures"));
    let entry = desk.takes(CaptureKind::Video, "Demo", 1_000);
    let mut project = VideoProject {
        entry: CaptureEntry {
            duration_ms: 10_000,
            ..entry.clone()
        },
        clicks: vec![click_at(1_000)],
        keys: Vec::new(),
        parts: VideoParts::default(),
        camera_moves: Vec::new(),
        edit: None,
    };
    change(&mut project);
    desk.desk().taken[0] = project.entry.clone();
    desk.desk().project = Some(project);
    cx.update(|cx| {
        load_fonts(cx).unwrap();
        cx.set_global(store);
        let keys: Keys = Arc::new(|_| Ok(None));
        crate::preferences::install(cx).unwrap();
        recorder::install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
        let outside = annotate::testing::FakeOutside::default();
        annotate::install(keys, |_, messages| outside.listen(messages), cx).unwrap();
        movies.install(cx);
        install(|_, messages| desk.listen(messages), cx).unwrap();
    });
    let (view, cx) = cx.add_window_view(|window, cx| VideoWindow::new(entry.id, window, cx));
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1100.), px(760.)));
    let mut editor = None;
    for _ in 0..200 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(16));
        editor = view.read_with(cx, |view, _| view.editor().cloned());
        if editor.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut test = Test {
        movies,
        desk,
        editor: editor.expect("the editor"),
        cx,
        _folder: folder,
    };
    test.wait(300);
    test
}

impl Test<'_> {
    fn wait(&mut self, ms: u64) {
        for _ in 0..ms.div_ceil(16) {
            self.cx.executor().advance_clock(Duration::from_millis(16));
            self.cx.run_until_parked();
        }
    }

    fn until(&mut self, what: &str, check: impl Fn(&mut Self) -> bool) {
        for _ in 0..400 {
            if check(self) {
                return;
            }
            self.wait(50);
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("never {what}");
    }

    fn at(&mut self, id: &'static str) -> gpui::Bounds<Pixels> {
        self.cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("no {id}"))
    }

    fn click(&mut self, id: &'static str) {
        let middle = self.at(id).center();
        self.cx.simulate_click(middle, Modifiers::none());
        self.wait(48);
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.wait(48);
    }

    fn drag(&mut self, from: Point<Pixels>, by: Point<Pixels>) {
        let none = Modifiers::none();
        self.cx.simulate_mouse_down(from, MouseButton::Left, none);
        self.cx
            .simulate_mouse_move(from + by, MouseButton::Left, none);
        self.cx
            .simulate_mouse_up(from + by, MouseButton::Left, none);
        self.wait(48);
    }

    /// A place of the timeline, from 0 to 1.
    fn scrub(&mut self, share: f32) {
        let line = self.at("timeline");
        let at = point(line.left() + line.size.width * share, line.top() + px(4.));
        self.cx.simulate_click(at, Modifiers::none());
        self.wait(48);
    }

    fn edit(&self) -> VideoEdit {
        self.editor
            .read_with(self.cx, |this, _| this.state.edit().clone())
    }

    fn time(&self) -> f64 {
        self.editor.read_with(self.cx, |this, _| this.state.time)
    }

    fn reel(&self, name: &str) -> Reel {
        let reels = self.movies.reels.borrow();
        let found = reels.iter().find(|reel| reel.path.ends_with(name));
        found.cloned().unwrap_or_else(|| panic!("no {name}"))
    }
}

#[gpui::test]
fn cuts_a_recording_and_plays_only_what_stays(cx: &mut TestAppContext) {
    let mut test = open(cx, |_| {});
    test.scrub(0.2);
    test.keys("s");
    test.scrub(0.6);
    test.click("split");
    let whole = [
        clip(0., 2_000.),
        clip(2_000., 6_000.),
        clip(6_000., 10_000.),
    ];
    let near = |clips: &[VideoClip], wanted: &[VideoClip]| {
        clips.len() == wanted.len()
            && clips.iter().zip(wanted).all(|(a, b)| {
                (a.start_ms - b.start_ms).abs() < 20. && (a.end_ms - b.end_ms).abs() < 20.
            })
    };
    assert!(near(&test.edit().clips, &whole), "{:?}", test.edit().clips);

    test.click("clip-1");
    test.keys("backspace");
    assert!(near(&test.edit().clips, &[whole[0], whole[2]]));

    // From the first part to the last one, and to the end of that.
    test.scrub(0.15);
    test.keys("space");
    assert!(test.reel("Demo.mp4").plays);
    test.until("past the cut", |test| test.time() > 6_100.);
    test.until("over", |test| !test.reel("Demo.mp4").plays);
    assert_eq!(test.time(), 10_000.);
    test.click("play");
    assert!(test.time() < 1_000.);
    test.keys("space");

    // An edge goes no further than its neighbour, and it is one step to undo.
    let edge = test.at("clip-1-start").center();
    test.drag(edge, point(px(-900.), px(0.)));
    assert!((test.edit().clips[1].start_ms - 2_000.).abs() < 20.);
    test.keys("ctrl-z");
    assert!(near(&test.edit().clips, &[whole[0], whole[2]]));
    test.keys("ctrl-z");
    assert!(near(&test.edit().clips, &whole));
    test.keys("ctrl-shift-z");
    test.until("saved", |test| {
        let saved = test.desk.desk().edits.last().cloned();
        saved.is_some_and(|edit| near(&edit.clips, &[whole[0], whole[2]]))
    });
}

#[gpui::test]
fn zooms_where_the_person_clicked_and_where_they_aim(cx: &mut TestAppContext) {
    let mut test = open(cx, |_| {});
    test.scrub(0.1);
    test.keys("z");
    let zoom = test.edit().zooms[0];
    assert_eq!((zoom.x, zoom.y, zoom.scale), (0.2, 0.3, 2.));
    let chosen = |test: &Test| {
        test.editor
            .read_with(test.cx, |this, _| (this.state.selection, this.tab))
    };
    assert_eq!(chosen(&test), (Some(Selection::Zoom(0)), Tab::Zoom));

    let frame = test.at("video-aim");
    let aimed = frame.origin + point(frame.size.width * 0.75, frame.size.height * 0.5);
    test.drag(aimed - point(px(50.), px(0.)), point(px(50.), px(0.)));
    let zoom = test.edit().zooms[0];
    let near = (zoom.x - 0.75).abs() < 0.01 && (zoom.y - 0.5).abs() < 0.01;
    assert!(near, "{zoom:?} {frame:?}");

    let line = test.at("zoom-size");
    test.cx.simulate_click(line.center(), Modifiers::none());
    test.wait(48);
    let half = test.edit().zooms[0].scale;
    assert!((half - 3.1).abs() < 0.11, "{half}");
    test.keys("right");
    assert!((test.edit().zooms[0].scale - half - 0.1).abs() < 0.001);

    let middle = test.at("zoom-0").center();
    let second = test.at("timeline").size.width * 0.1;
    let before = test.edit().zooms[0];
    test.drag(middle, point(second, px(0.)));
    let after = test.edit().zooms[0];
    assert!((after.start_ms - before.start_ms - 1_000.).abs() < 20.);
    test.click("delete-zoom");
    assert_eq!(test.edit().zooms, []);

    test.click("zoom-clicks");
    let zoom = test.edit().zooms[0];
    assert_eq!((zoom.start_ms, zoom.end_ms), (200., 2_500.));
}

#[gpui::test]
fn the_camera_and_the_sounds_go_with_the_picture(cx: &mut TestAppContext) {
    let place = CameraPlace {
        x: 0.7,
        y: 0.6,
        width: 0.2,
        height: 0.32,
        radius: 0.5,
    };
    let mut test = open(cx, |project| {
        project.parts = VideoParts {
            screen: Some("/parts/screen.mp4".into()),
            camera: Some("/parts/camera.mp4".into()),
            microphone: Some("/parts/microphone.m4a".into()),
            system: Some("/parts/system.m4a".into()),
        };
        project.camera_moves = vec![CameraMove { t_ms: 0, place }];
        project.keys = vec![VideoKeyPress {
            t_ms: 900,
            keys: vec!["⌘".into(), "C".into()],
        }];
    });
    let parts = ["screen.mp4", "camera.mp4", "microphone.m4a", "system.m4a"];
    let volumes = |test: &Test| parts.map(|part| test.reel(part).volume);
    assert_eq!(volumes(&test), [0., 0., 1., 1.]);
    test.keys("space");
    test.wait(200);
    assert!(parts.iter().all(|part| test.reel(part).plays));
    test.keys("space");
    test.scrub(0.1);
    let places = parts.map(|part| test.reel(part).position);
    assert!(places.iter().all(|place| *place == places[0]), "{places:?}");
    assert!(parts.iter().all(|part| !test.reel(part).plays));

    test.click("tab-tracks");
    test.click("mute-system");
    assert_eq!(volumes(&test), [0., 0., 1., 0.]);
    test.click("sound");
    assert_eq!(volumes(&test), [0.; 4]);
    // Only the one that is turned up comes back.
    test.click("mute-microphone");
    assert_eq!(volumes(&test), [0., 0., 1., 0.]);

    test.click("show-keys");
    test.click("show-clicks");
    assert!(test.edit().show_keys && test.edit().show_clicks);
    assert!(test.cx.debug_bounds("video-keys").is_some());

    let frame = test.at("video-frame");
    let camera = test.at("video-camera").center();
    test.drag(camera, point(-frame.size.width * 0.3, px(0.)));
    let moved = test.edit().camera.unwrap();
    assert!((moved.x - 0.4).abs() < 0.01, "{moved:?}");
    test.click("camera-wide");
    assert!(test.edit().camera.unwrap().width > moved.width);
    let corner = test.at("video-camera-corner").center();
    let before = test.edit().camera.unwrap();
    test.drag(corner, point(px(0.), frame.size.height * 0.05));
    let grown = test.edit().camera.unwrap();
    assert!(
        (grown.height - before.height - 0.1).abs() < 0.01,
        "{grown:?}"
    );
    test.click("camera-back");
    assert_eq!(test.edit().camera, None);
    test.click("show-camera");
    assert!(test.cx.debug_bounds("video-camera").is_none());
}

#[gpui::test]
fn exports_what_was_edited_and_tells_how_it_went(cx: &mut TestAppContext) {
    let mut test = open(cx, |project| project.clicks.clear());
    test.click("plain-3");
    assert_eq!(test.edit().backdrop.colors.len(), 1);
    test.click("tab-export");
    test.click("export-resolution");
    test.keys("down down enter");
    test.desk.desk().exporting = Some(0.4);
    test.click("export");
    test.until("asked", |test| test.desk.desk().exports.len() == 1);
    let asked = test.desk.desk().exports[0].clone();
    assert_eq!(asked.edit, test.edit());
    assert_eq!(
        (asked.output, asked.codec),
        (RecordingOutput::Mp4, VideoCodec::H264)
    );
    // Never larger than the recording.
    assert_eq!((asked.width, asked.height, asked.fps), (640, 400, 30));
    test.until("going on", |test| {
        test.cx.debug_bounds("exporting").is_some()
    });
    test.wait(300);
    test.click("export-cancel");
    test.until("cancelled", |test| test.cx.debug_bounds("export").is_some());
    assert!(test.cx.debug_bounds("exported").is_none());

    let told = Rc::<RefCell<usize>>::default();
    let heard = told.clone();
    let _listening = test
        .cx
        .update(|_, cx| cx.subscribe(&captures(cx), move |_, _, _| *heard.borrow_mut() += 1));
    test.desk.desk().exporting = None;
    test.click("export");
    test.until("exported", |test| {
        test.cx.debug_bounds("exported").is_some()
    });
    assert!(*told.borrow() > 0);
    test.click("export-reveal");
    assert_eq!(test.desk.desk().revealed.len(), 1);

    test.desk.desk().refuses = Some("No room on the disk.".into());
    test.click("export");
    test.until("failed", |test| {
        test.cx.debug_bounds("export-failed").is_some()
    });
}

#[gpui::test]
fn a_recording_that_says_nothing_of_itself_is_measured(cx: &mut TestAppContext) {
    let test = open(cx, |project| {
        project.entry.duration_ms = 0;
        project.entry.width = 0;
        project.entry.height = 0;
    });
    assert_eq!(test.edit().clips, [clip(0., 10_000.)]);
    let kept = test.editor.read_with(test.cx, |this, _| {
        Arc::ptr_eq(this.state.kept(), &this.saved)
    });
    assert!(kept || test.desk.desk().edits.is_empty());
}
