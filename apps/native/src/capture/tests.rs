use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anlg_annotate_engine::Finalized;
use anlg_capture_engine::{
    AnnotationCardAction, CaptureEvent, CaptureKind, CardActionKind, SystemShortcuts, VideoClick,
};
use anlg_capture_runtime::{Phase, ScreenAccess};
use anlg_global_shortcuts::CaptureAction;
use anlg_note_library::captures::MeetingCapture;
use gpui::{Context, Entity, TestAppContext};
use image::RgbaImage;
use serde_json::Value;

use super::{
    Act, CaptureNews, Captures, SystemKeys, Toast, captures, install, kind_name, system_keys,
    testing::FakeOutside,
};
use crate::{
    annotate::{self, Annotated, annotate},
    audio::testing::FakeSound,
    recorder::{self, recorder},
    store::{self, CaptureKeys, Store},
    views::capture_editor::Output,
};

struct Open<'a> {
    _folder: tempfile::TempDir,
    store: Store,
    outside: FakeOutside,
    annotations: annotate::testing::FakeOutside,
    captures: Entity<Captures>,
    toasts: Arc<Mutex<Vec<Toast>>>,
    cx: &'a mut TestAppContext,
}

fn on() -> Vec<(&'static str, Value)> {
    vec![
        ("capture_enabled", true.into()),
        ("capture_shortcut_area", "Ctrl+Shift+4".into()),
    ]
}

fn open<'a>(settings: Vec<(&'static str, Value)>, cx: &'a mut TestAppContext) -> Open<'a> {
    open_with(FakeOutside::default(), settings, cx)
}

fn open_with<'a>(
    outside: FakeOutside,
    settings: Vec<(&'static str, Value)>,
    cx: &'a mut TestAppContext,
) -> Open<'a> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    cx.executor().allow_parking();
    set(&store, settings);
    outside.keeps_in(folder.path().join("captures"));
    let annotations = annotate::testing::FakeOutside::default();
    let toasts = Arc::<Mutex<Vec<Toast>>>::default();
    let captures = cx.update(|cx| {
        cx.set_global(store.clone());
        let keys: store::Keys = Arc::new(|_| Ok(None));
        crate::preferences::install(cx).unwrap();
        recorder::install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
        annotate::install(keys, |_, messages| annotations.listen(messages), cx).unwrap();
        install(|_, messages| outside.listen(messages), cx).unwrap();
        let (captures, toasts) = (captures(cx), toasts.clone());
        cx.subscribe(&captures, move |_, event, _| {
            if let CaptureNews::Notice(toast) = event {
                toasts.lock().unwrap().push(toast.clone());
            }
        })
        .detach();
        captures
    });
    let mut open = Open {
        _folder: folder,
        store,
        outside,
        annotations,
        captures,
        toasts,
        cx,
    };
    open.until("the settings", |open| {
        let read = |it: &Captures, _: &_| it.choices.is_some();
        open.captures.read_with(open.cx, read).then_some(())
    });
    open
}

fn set(store: &Store, settings: Vec<(&'static str, Value)>) {
    store
        .block_on(|db| async move {
            for (key, value) in settings {
                store::set_setting(&db, key, value).await?;
            }
            anyhow::Ok(())
        })
        .unwrap();
}

impl Open<'_> {
    fn until<T>(&mut self, what: &str, mut check: impl FnMut(&mut Self) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            self.cx.executor().advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
            if let Some(value) = check(self) {
                return value;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn phase(&mut self, phase: Phase) {
        self.until(&format!("{phase:?}"), |open| {
            let now = open.captures.read_with(open.cx, |it, _| it.phase());
            (now == phase).then_some(())
        });
    }

    fn toast(&mut self) -> Toast {
        self.until("a notice", |open| {
            let mut toasts = open.toasts.lock().unwrap();
            (!toasts.is_empty()).then(|| toasts.remove(0))
        })
    }

    fn note(&self) -> String {
        self.store
            .block_on(|db| async move { store::create_note(&db, "").await })
            .unwrap()
    }

    fn attached(&self, note: &str) -> Vec<(MeetingCapture, PathBuf)> {
        let (files, note) = (self.store.files(), note.to_owned());
        let (captures, files) = self
            .store
            .block_on(|db| async move { store::meeting_captures(&db, &files, &note).await })
            .unwrap();
        let with_file = |capture: MeetingCapture| {
            let file = files[&capture.attachment_id].clone();
            (capture, file)
        };
        captures.into_iter().map(with_file).collect()
    }

    /// Does what the editor of a capture asks.
    fn put(&mut self, id: &str, close_after_copy: bool, output: Output) {
        let done = Arc::<Mutex<bool>>::default();
        let ended = done.clone();
        self.captures.update(self.cx, |it, cx| {
            let put = it.put(id.to_owned(), close_after_copy, output, cx);
            cx.spawn(async move |_, _| {
                put.await.unwrap();
                *ended.lock().unwrap() = true;
            })
            .detach();
        });
        self.until("the edited picture", |_| done.lock().unwrap().then_some(()));
    }
}

#[gpui::test]
fn a_shortcut_takes_a_screenshot_and_says_where_it_is(cx: &mut TestAppContext) {
    let mut settings = on();
    settings.extend([
        ("capture_folder", "/pictures".into()),
        ("capture_save_to_folder", true.into()),
        ("capture_copy_to_clipboard", true.into()),
        ("capture_show_card", false.into()),
        ("capture_image_format", "jpeg".into()),
    ]);
    let mut open = open(settings, cx);
    let keys = CaptureKeys {
        area: vec!["Ctrl+Shift+4".into()],
        ..CaptureKeys::default()
    };
    let held = open.outside.desk().held.last().unwrap().clone();
    assert_eq!(held.area, keys.area);

    // Nobody looks at Librelog.
    open.outside.press(CaptureAction::Area);
    open.until("the capture", |open| {
        (open.outside.desk().taken.len() == 1).then_some(())
    });
    open.phase(Phase::Idle);
    open.outside.desk().taken.clear();
    open.outside.desk().screenshots.clear();
    let window = open.cx.add_empty_window();
    window.update(|window, _| window.activate_window());
    open.outside.press(CaptureAction::Area);
    let toast = open.toast();
    assert_eq!(
        toast.text,
        "Screenshot saved. Also copied to the clipboard."
    );
    let path = open.outside.desk().taken[0].path.clone();
    assert_eq!(toast.act, Some(Act::Reveal(path.clone().into())));
    let act = toast.act.unwrap();
    open.captures.update(open.cx, |it, cx| it.act(act, cx));
    {
        let desk = open.outside.desk();
        assert_eq!(desk.revealed, [PathBuf::from(path)]);
        let request = &desk.screenshots[0];
        assert_eq!(request.save_dir.as_deref(), Some("/pictures"));
        assert_eq!(request.format, anlg_capture_engine::ImageFormat::Jpeg);
        assert_eq!(request.labels.keep.as_deref(), Some("Keep"));
        assert_eq!(request.labels.bar["system_audio"], "System audio");
    }

    // Turned off, it lets go of the keys and does nothing.
    set(&open.store, vec![("capture_enabled", false.into())]);
    open.until("no keys", |open| {
        (open.outside.desk().held.last() == Some(&CaptureKeys::default())).then_some(())
    });
    open.outside.press(CaptureAction::Fullscreen);
    open.cx.run_until_parked();
    assert_eq!(open.outside.desk().screenshots.len(), 1);
}

#[gpui::test]
fn the_shortcut_of_a_recording_stops_it_or_takes_its_selector_down(cx: &mut TestAppContext) {
    let mut open = open(on(), cx);
    open.outside.desk().waits = true;
    open.outside.press(CaptureAction::Gif);
    open.until("the selector", |open| {
        (open.outside.desk().phase == Phase::Selecting).then_some(())
    });
    open.outside.press(CaptureAction::Gif);
    open.phase(Phase::Idle);
    assert_eq!(open.outside.desk().cancelled, 1);
    assert!(open.outside.desk().taken.is_empty());

    open.outside.desk().waits = false;
    open.outside.press(CaptureAction::Record);
    open.phase(Phase::Recording);
    // Turned off meanwhile, it can still be stopped.
    set(&open.store, vec![("capture_enabled", false.into())]);
    open.until("it is off", |open| {
        let off = |it: &Captures, _: &_| it.choices.as_ref().is_some_and(|it| !it.on);
        open.captures.read_with(open.cx, off).then_some(())
    });
    open.outside.press(CaptureAction::Record);
    open.phase(Phase::Idle);
    let kind = open.outside.desk().taken[0].kind;
    assert_eq!(kind, CaptureKind::Video);
}

#[gpui::test]
fn says_when_the_screen_is_not_allowed_and_what_went_wrong(cx: &mut TestAppContext) {
    let mut open = open(on(), cx);
    {
        let mut desk = open.outside.desk();
        desk.access = ScreenAccess::NotDetermined;
        desk.then_access = ScreenAccess::Denied;
    }
    open.outside.press(CaptureAction::Area);
    let toast = open.toast();
    assert!(
        toast.failed
            && toast
                .text
                .starts_with("Librelog can't capture the screen. Allow")
    );
    let act = toast.act.unwrap();
    open.captures.update(open.cx, |it, cx| it.act(act, cx));
    assert_eq!(open.outside.desk().settings_opened, 1);

    {
        let mut desk = open.outside.desk();
        desk.access = ScreenAccess::Granted;
        desk.refuses = Some("Could not capture the screen: it is off".into());
    }
    open.outside.press(CaptureAction::Area);
    let toast = open.toast();
    assert_eq!(toast.text, "Could not capture the screen: it is off");
    assert!(toast.failed && open.outside.desk().taken.is_empty());
}

#[gpui::test]
fn the_buttons_of_a_card_open_the_editor_and_the_file(cx: &mut TestAppContext) {
    let mut open = open(on(), cx);
    let picture = open.outside.takes(CaptureKind::Screenshot, "Shot", 1);
    let video = open.outside.takes(CaptureKind::Video, "Movie", 2);
    let press = |open: &Open, id: &str, action| {
        open.outside.happens(CaptureEvent::CardAction {
            id: id.into(),
            action,
        });
    };
    press(&open, &video.id, CardActionKind::Open);
    open.until("the file", |open| {
        (open.outside.desk().opened == [PathBuf::from(&video.path)]).then_some(())
    });
    press(&open, &picture.id, CardActionKind::Edit);
    open.until("the editor", |open| {
        (open.cx.windows().len() == 1).then_some(())
    });
    // The same one again only comes to the front.
    press(&open, &picture.id, CardActionKind::Edit);
    press(&open, "gone", CardActionKind::Edit);
    let toast = open.toast();
    assert_eq!(toast.text, "This one is no longer in your captures.");
    assert_eq!(open.cx.windows().len(), 1);

    let may = |open: &Open| {
        [
            CaptureKind::Screenshot,
            CaptureKind::Video,
            CaptureKind::Gif,
        ]
        .map(|kind| open.captures.read_with(open.cx, |it, _| it.may_edit(kind)))
    };
    assert_eq!(may(&open), [true, false, false]);
    open.outside.desk().edits_videos = true;
    assert_eq!(may(&open), [true, true, false]);
    let movies = crate::video::testing::FakeMovies::default();
    open.cx.update(|cx| movies.install(cx));
    press(&open, &video.id, CardActionKind::Edit);
    open.until("the editor of the video", |open| {
        (open.cx.windows().len() == 2 && movies.reel().path == PathBuf::from(&video.path))
            .then_some(())
    });
}

#[gpui::test]
fn the_pin_of_a_card_puts_it_in_the_meeting_and_an_edit_follows(cx: &mut TestAppContext) {
    let mut open = open(on(), cx);
    let note = open.note();
    let recorded = note.clone();
    open.cx.update(|cx| {
        recorder(cx).update(cx, |recorder, cx| recorder.start(recorded, cx));
    });
    open.until("the meeting", |open| {
        (open.outside.desk().meeting.as_ref() == Some(&note)).then_some(())
    });
    let entry = open.outside.takes(CaptureKind::Screenshot, "Shot", 5_000);
    for _ in 0..2 {
        open.outside.happens(CaptureEvent::Attach {
            entry: entry.clone(),
            meeting: note.clone(),
        });
    }
    assert_eq!(open.toast().text, "Attached to the meeting");
    assert_eq!(open.outside.desk().attached, [(entry.id.clone(), true)]);
    let (capture, copy) = open.attached(&note).remove(0);
    assert_eq!((capture.width, capture.height), (640, 400));
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        std::fs::read(&entry.path).unwrap()
    );

    let png = anlg_capture_editor::to_png(&RgbaImage::new(8, 4)).unwrap();
    open.put(&entry.id, false, Output::Save { png: png.clone() });
    open.until("the new copy", |open| {
        let (_, copy) = open.attached(&note).remove(0);
        (std::fs::read(copy).ok()? == png).then_some(())
    });

    // Its note is gone.
    let deleted = note.clone();
    open.store
        .block_on(|db| async move { store::trash_note(&db, &deleted).await })
        .unwrap();
    open.outside.happens(CaptureEvent::Attach {
        entry,
        meeting: note,
    });
    let toast = open.toast();
    assert!(toast.failed);
    assert_eq!(
        toast.text,
        "Could not attach it to the meeting. The meeting's note no longer exists."
    );
}

#[gpui::test]
fn an_annotation_leaves_a_card_whose_buttons_work(cx: &mut TestAppContext) {
    let mut open = open(vec![], cx);
    let note = open.note();
    let folder = open._folder.path().join("a1");
    std::fs::create_dir(&folder).unwrap();
    let sheet = folder.join("contact-sheet.png");
    RgbaImage::new(4, 4).save(&sheet).unwrap();
    open.annotations.desk().made.push(Finalized {
        id: "a1".into(),
        dir: folder.to_string_lossy().into_owned(),
        summary: "Move this button".into(),
        contact_sheet: sheet.to_string_lossy().into_owned(),
    });
    let meeting = Some(note.clone());
    open.cx.update(|cx| {
        annotate(cx).update(cx, |_, cx| {
            cx.emit(Annotated::Made {
                id: "a1".into(),
                meeting,
            });
        });
    });
    open.until("the card", |open| {
        let desk = open.outside.desk();
        let card = desk.annotations.first()?;
        assert_eq!(card.meeting.as_ref(), Some(&note));
        assert_eq!(card.duration_ms, 2_000);
        Some(())
    });

    let press = |open: &Open, id: &str, action| {
        open.outside.happens(CaptureEvent::AnnotationCard {
            id: id.into(),
            action,
            meeting: Some(note.clone()),
        });
    };
    press(&open, "a1", AnnotationCardAction::Copy);
    press(&open, "a1", AnnotationCardAction::Show);
    press(&open, "a1", AnnotationCardAction::Open);
    open.until("the buttons", |open| {
        let desk = open.outside.desk();
        (desk.copied == ["Move this button"]
            && desk.revealed.len() == 1
            && desk.opened == [sheet.clone()])
        .then_some(())
    });
    press(&open, "a1", AnnotationCardAction::Attach);
    assert_eq!(open.toast().text, "Attached to the meeting");
    let (attached, _) = open.attached(&note).remove(0);
    assert_eq!(attached.summary.as_deref(), Some("Move this button"));
    press(&open, "a2", AnnotationCardAction::Copy);
    assert_eq!(open.toast().text, "The annotation no longer exists.");
}

#[gpui::test]
fn the_editor_saves_over_it_or_keeps_another(cx: &mut TestAppContext) {
    let mut open = open(on(), cx);
    let entry = open.outside.takes(CaptureKind::Screenshot, "Shot", 1);
    let picture = || RgbaImage::new(8, 4);
    let png = anlg_capture_editor::to_png(&picture()).unwrap();
    let copy = |edited| Output::Copy {
        picture: picture(),
        edited,
    };
    open.put(&entry.id, false, copy(true));
    {
        let desk = open.outside.desk();
        assert_eq!(desk.pictures, [(8, 4)]);
        assert!(desk.taken.len() == 1 && desk.closed.is_empty());
    }
    // The window closes, so what was drawn is kept beside it.
    open.put(&entry.id, true, copy(true));
    {
        let desk = open.outside.desk();
        assert_eq!(desk.closed, std::slice::from_ref(&entry.id));
        assert_eq!(std::fs::read(&desk.taken[1].path).unwrap(), png);
        assert_ne!(std::fs::read(&entry.path).unwrap(), png);
    }
    let to = open._folder.path().join("elsewhere.png");
    open.put(
        &entry.id,
        false,
        Output::SaveAs {
            png: png.clone(),
            to: to.clone(),
        },
    );
    assert_eq!(open.outside.desk().exported, [to]);
    open.put(&entry.id, false, Output::Open { png });
    open.until("the image app", |open| {
        let desk = open.outside.desk();
        let last = PathBuf::from(&desk.taken.last()?.path);
        (desk.taken.len() == 3 && desk.opened == [last]).then_some(())
    });
}

#[gpui::test]
fn a_video_becomes_an_annotation_with_its_clicks(cx: &mut TestAppContext) {
    let mut settings = on();
    settings.push(("annotate_enabled", true.into()));
    let mut open = open(settings, cx);
    let video = open.outside.takes(CaptureKind::Video, "Movie", 2);
    open.outside.desk().clicks = vec![VideoClick {
        t_ms: 7,
        x: 0.5,
        y: 0.5,
    }];
    open.until("annotations are on", |open| {
        let on = open.cx.update(|cx| annotate(cx).read(cx).is_on());
        on.then_some(())
    });
    open.captures.update(open.cx, |it, cx| {
        it.annotate_video(&video, cx).detach();
    });
    open.until("the video", |open| {
        let desk = open.annotations.desk();
        let read = desk.videos.first()?;
        assert_eq!((read.path.as_str(), read.clicks[0].t_ms), (&*video.path, 7));
        Some(())
    });
}

#[gpui::test]
fn closing_finishes_what_records(cx: &mut TestAppContext) {
    let mut open = open(on(), cx);
    open.outside.press(CaptureAction::Record);
    open.phase(Phase::Recording);
    let finished = open.captures.read_with(open.cx, |it, cx| it.finish(cx));
    finished.detach();
    open.until("the end", |open| {
        (open.outside.desk().finished == 1).then_some(())
    });
    assert_eq!(kind_name(anlg_capture_runtime::Kind::Gif), "GIF");
}

const OWN: &str = "Ctrl+Alt+KeyA";

/// A Mac whose shortcuts for screenshots are on.
fn mac<'a>(cx: &'a mut TestAppContext) -> Open<'a> {
    let outside = FakeOutside::default();
    outside.desk().system_keys = Some(SystemShortcuts {
        area: true,
        fullscreen: true,
        options: true,
        replaced: false,
    });
    let settings = vec![
        ("capture_enabled", true.into()),
        ("capture_shortcut_area", OWN.into()),
    ];
    open_with(outside, settings, cx)
}

impl Open<'_> {
    fn system_keys(&mut self, act: impl FnOnce(&mut SystemKeys, &mut Context<SystemKeys>)) {
        let keys = self.cx.update(|cx| system_keys(cx).unwrap());
        keys.update(self.cx, act);
        self.until("the shortcuts of the system", |open| {
            (!keys.read_with(open.cx, |it, _| it.is_busy())).then_some(())
        });
    }

    fn chosen(&mut self) -> (bool, bool, String) {
        self.cx.update(|cx| {
            let settings = crate::preferences::preferences(cx).read(cx).settings();
            (
                settings.is_on("capture_enabled"),
                settings.is_on("capture_replace_system_shortcuts"),
                settings.text("capture_shortcut_area"),
            )
        })
    }
}

#[gpui::test]
fn the_shortcuts_of_the_system_are_taken_and_given_back(cx: &mut TestAppContext) {
    let mut open = mac(cx);
    open.system_keys(|it, cx| it.replace(true, cx));
    let taken = "Super+Shift+Digit4".to_owned();
    assert_eq!(open.chosen(), (true, true, taken.clone()));
    // With them on, the captures leave none behind.
    open.cx.update(super::turn_captures_off);
    open.system_keys(|_, _| {});
    assert_eq!(open.chosen(), (false, false, OWN.into()));
    assert!(open.outside.desk().system_keys.unwrap().area);
}

#[gpui::test]
fn one_that_the_system_keeps_waits_for_the_person(cx: &mut TestAppContext) {
    let mut open = mac(cx);
    open.outside.desk().stubborn = true;
    open.system_keys(|it, cx| it.replace(true, cx));
    assert_eq!(open.chosen(), (true, false, OWN.into()));
    let keys = open.cx.update(|cx| system_keys(cx).unwrap());
    assert!(keys.read_with(open.cx, SystemKeys::need_a_hand));
    open.outside.desk().system_keys.as_mut().unwrap().options = false;
    open.system_keys(|it, cx| it.check_again(cx));
    assert_eq!(open.chosen(), (true, true, "Super+Shift+Digit4".into()));
    assert!(!keys.read_with(open.cx, SystemKeys::need_a_hand));
}

#[gpui::test]
fn what_fails_changes_no_setting(cx: &mut TestAppContext) {
    let mut open = mac(cx);
    open.outside.desk().refuses = Some("No.".into());
    open.cx.update(super::turn_captures_off);
    open.system_keys(|_, _| {});
    let keys = open.cx.update(|cx| system_keys(cx).unwrap());
    assert!(keys.read_with(open.cx, |it, _| it.problem().is_some()));
    assert_eq!(open.chosen(), (true, false, OWN.into()));
}
