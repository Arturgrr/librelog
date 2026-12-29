use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anlg_annotate_engine::Target;
use anlg_annotate_runtime::{Event, Phase, Place, PlaceTarget, ScreenAccess, VideoClick};
use anlg_global_shortcuts::{AnnotateShortcutEvent, Event as Key};
use gpui::{Entity, TestAppContext};
use serde_json::{Value, json};

use super::{Act, Annotate, Annotated, Hold, Toast, annotate, install, testing::FakeOutside};
use crate::{
    audio::testing::{FakeSound, serve_speech},
    recorder,
    store::{self, AnnotateKeys, Kept, Store},
};

struct Open<'a> {
    folder: tempfile::TempDir,
    store: Store,
    outside: FakeOutside,
    annotate: Entity<Annotate>,
    toasts: Arc<Mutex<Vec<Toast>>>,
    cx: &'a mut TestAppContext,
}

const START: Key = Key::Annotate(AnnotateShortcutEvent::Start);
const STOP: Key = Key::Annotate(AnnotateShortcutEvent::Stop);

/// The settings of a person who annotates with a model that gives this answer.
fn settings(status: u16, answer: Value) -> Vec<(&'static str, Value)> {
    let answer = answer.to_string();
    let address = serve_speech(move || (status, answer.clone())).unwrap();
    vec![
        ("annotate_enabled", true.into()),
        ("annotate_shortcut", "Ctrl+Shift+F8".into()),
        ("annotate_paste_shortcut", "Ctrl+Shift+F9".into()),
        ("current_stt_provider", "openai_compatible".into()),
        ("current_stt_model", "whisper".into()),
        (
            "ai_provider:stt:openai_compatible",
            json!({ "type": "stt", "base_url": address }),
        ),
    ]
}

fn says(text: &str) -> Vec<(&'static str, Value)> {
    settings(200, json!({ "text": text }))
}

fn open<'a>(
    settings: Vec<(&'static str, Value)>,
    prepare: impl FnOnce(&FakeOutside),
    cx: &'a mut TestAppContext,
) -> Open<'a> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    cx.executor().allow_parking();
    set(&store, settings);
    let outside = FakeOutside::default();
    outside.records_in(folder.path().to_owned());
    prepare(&outside);
    let toasts = Arc::<Mutex<Vec<Toast>>>::default();
    let annotate = cx.update(|cx| {
        cx.set_global(store.clone());
        let keys: store::Keys = Arc::new(|_| Ok(None));
        crate::preferences::install(cx).unwrap();
        recorder::install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
        install(keys, |_, messages| outside.listen(messages), cx).unwrap();
        let (annotate, toasts) = (annotate(cx), toasts.clone());
        cx.subscribe(&annotate, move |_, event, _| {
            if let Annotated::Notice(toast) = event {
                toasts.lock().unwrap().push(toast.clone());
            }
        })
        .detach();
        annotate
    });
    let mut open = Open {
        folder,
        store,
        outside,
        annotate,
        toasts,
        cx,
    };
    open.until("the settings", |open| {
        let desk = open.outside.desk();
        (!desk.kept.is_empty()).then_some(())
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

fn terminal() -> Place {
    Place {
        key: "app:terminal".into(),
        app: "Terminal".into(),
        title: Some("claude".into()),
        target: PlaceTarget {
            pid: 7,
            window: Some("70".into()),
        },
    }
}

fn browser() -> Place {
    Place {
        key: "site:localhost".into(),
        app: "Firefox".into(),
        title: None,
        target: PlaceTarget {
            pid: 8,
            window: Some("80".into()),
        },
    }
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
            let now = open.annotate.read_with(open.cx, |it, _| it.phase());
            (now == phase).then_some(())
        });
    }

    /// The next thing it says.
    fn toast(&mut self) -> Toast {
        self.until("a notice", |open| {
            let mut toasts = open.toasts.lock().unwrap();
            (!toasts.is_empty()).then(|| toasts.remove(0))
        })
    }

    fn record(&mut self) -> Toast {
        self.outside.press(START);
        self.phase(Phase::Recording);
        self.outside.press(STOP);
        self.toast()
    }
}

#[gpui::test]
fn records_transcribes_and_leaves_the_summary_on_the_clipboard(cx: &mut TestAppContext) {
    let mut choices = says("Move this button.");
    choices.extend([
        ("annotate_target", "area".into()),
        ("annotate_ink_color", "#34c759".into()),
        ("annotate_clicks", false.into()),
        ("annotate_retention", "month".into()),
        ("microphone_device", "Desk".into()),
        ("annotate_pen_shortcut", "Shift+D".into()),
        (
            "shortcut_bindings",
            r#"{"annotate_shortcut":{"more":["Ctrl+Alt+A"]}}"#.into(),
        ),
    ]);
    let mut open = open(choices, |_| {}, cx);
    let keys = AnnotateKeys {
        start: vec!["Ctrl+Shift+F8".into(), "Ctrl+Alt+A".into()],
        paste: vec!["Ctrl+Shift+F9".into()],
        pen: vec!["Shift+D".into()],
    };
    assert_eq!(open.outside.desk().held, [Hold::Keys(keys)]);
    assert_eq!(open.outside.desk().kept, [Kept::Month]);

    open.outside.press(START);
    open.phase(Phase::Recording);
    {
        let desk = open.outside.desk();
        let recording = &desk.recordings[0];
        assert!(recording.narrate);
        assert_eq!(recording.labels.keep.as_deref(), Some("Keep"));
        let choices = &recording.choices;
        assert_eq!(choices.options.target, Target::Area);
        assert_eq!(choices.options.ink_color.as_deref(), Some("#34c759"));
        assert!(!choices.options.clicks && choices.options.pointing);
        assert_eq!(choices.microphone.chosen.as_deref(), Some("Desk"));
        assert_eq!(desk.held.last(), Some(&Hold::Recording(true)));
    }
    open.outside
        .press(Key::Annotate(AnnotateShortcutEvent::InkOn));
    open.outside
        .press(Key::Annotate(AnnotateShortcutEvent::InkOff));
    open.outside
        .press(Key::Annotate(AnnotateShortcutEvent::Pen));
    open.outside.press(STOP);

    let toast = open.toast();
    assert!(toast.text.starts_with("Annotation ready."), "{toast:?}");
    assert!(!toast.failed && matches!(toast.act, Some(Act::Reveal(_))));
    open.phase(Phase::Idle);
    let desk = open.outside.desk();
    assert_eq!(desk.copied.as_deref(), Some("Said: Move this button."));
    assert_eq!(desk.ink, [true, false, true]);
    let transcript = desk.written[0].1.as_ref().unwrap();
    assert_eq!(transcript.model.as_deref(), Some("whisper"));
    assert_eq!(desk.held.last(), Some(&Hold::Recording(false)));
    drop(desk);
    let found = Arc::<Mutex<Option<String>>>::default();
    let listed = found.clone();
    open.annotate.update(open.cx, |it, cx| {
        let list = it.list(cx);
        cx.spawn(async move |_, _| {
            *listed.lock().unwrap() = Some(list.await.unwrap()[0].id.clone());
        })
        .detach();
    });
    let first = open.until("the list", |_| found.lock().unwrap().take());
    assert_eq!(first, "a1");
}

#[gpui::test]
fn a_discarded_one_leaves_nothing(cx: &mut TestAppContext) {
    let mut open = open(says("Never."), |_| {}, cx);
    open.outside.press(START);
    open.phase(Phase::Recording);
    open.outside.happens(Event::Discarded);
    open.phase(Phase::Idle);
    let desk = open.outside.desk();
    assert!(desk.copied.is_none() && desk.written.is_empty());
    assert!(open.toasts.lock().unwrap().is_empty());
}

#[gpui::test]
fn says_when_the_screen_or_the_microphone_is_not_allowed(cx: &mut TestAppContext) {
    let denied = |outside: &FakeOutside| {
        let mut desk = outside.desk();
        desk.access = ScreenAccess::NotDetermined;
        desk.then_access = ScreenAccess::Denied;
        desk.deaf = true;
    };
    let mut open = open(says("Never."), denied, cx);
    open.outside.press(START);
    let toast = open.toast();
    assert!(toast.failed && toast.text.starts_with("Librelog can't record the screen."));
    let act = toast.act.unwrap();
    assert_eq!(act, Act::OpenScreenSettings);
    open.annotate.update(open.cx, |it, cx| it.act(act, cx));
    open.phase(Phase::Idle);
    assert!(open.outside.desk().recordings.is_empty());

    {
        let mut desk = open.outside.desk();
        assert_eq!(desk.settings_opened, 1);
        desk.access = ScreenAccess::Granted;
    }
    open.outside.press(START);
    let toast = open.toast();
    assert!(toast.text.contains("without narration"), "{toast:?}");
    open.phase(Phase::Recording);
    assert!(!open.outside.desk().recordings[0].narrate);
}

#[gpui::test]
fn pastes_the_last_one_and_offers_the_same_place_again(cx: &mut TestAppContext) {
    let front = |outside: &FakeOutside| outside.desk().front = Some(browser());
    let mut open = open(says("Look here."), front, cx);
    open.outside.press(Key::PasteLastAnnotation);
    assert_eq!(open.toast().text, "There's no annotation to paste yet.");

    open.record();
    open.outside.desk().front = Some(terminal());
    open.outside.press(Key::PasteLastAnnotation);
    let file = open.folder.path().join(super::DESTINATIONS);
    open.until("the place", |_| file.exists().then_some(()));
    let typed = std::mem::take(&mut open.outside.desk().typed);
    let texts = [
        "/annotations/a1/contact\\ sheet.png".to_owned(),
        "Said: Look here.".to_owned(),
    ];
    assert_eq!(typed[0].trim_end(), texts[0]);
    assert_eq!(typed[1], texts[1]);

    open.outside.desk().front = Some(browser());
    let toast = open.record();
    assert!(toast.text.contains("Terminal (claude)"), "{toast:?}");
    let act = toast.act.unwrap();
    assert!(matches!(act, Act::PasteInto(..)));
    let again = act.clone();
    std::fs::remove_file(&file).unwrap();
    open.annotate.update(open.cx, |it, cx| it.act(act, cx));
    open.until("the paste", |_| file.exists().then_some(()));
    assert_eq!(open.outside.desk().pasted.len(), 1);
    open.outside.desk().gone = true;
    open.annotate.update(open.cx, |it, cx| it.act(again, cx));
    let toast = open.toast();
    assert!(toast.failed && toast.text.starts_with("Could not paste into Terminal."));
    let toast = open.record();
    assert!(matches!(toast.act, Some(Act::Reveal(_))), "{toast:?}");
}

#[gpui::test]
fn what_fails_is_said_and_the_next_one_works(cx: &mut TestAppContext) {
    let failing = settings(400, json!({ "error": { "message": "no such model" } }));
    let refuses = |outside: &FakeOutside| {
        outside.desk().refuses = Some("An annotation is already recording.".into());
    };
    let mut open = open(failing, refuses, cx);
    open.outside.press(START);
    let toast = open.toast();
    assert!(toast.failed);
    assert_eq!(toast.text, "An annotation is already in progress.");
    open.phase(Phase::Idle);

    // Without the words it is kept, and written again when that fails.
    {
        let mut desk = open.outside.desk();
        desk.refuses = None;
        desk.fails_to_write = 1;
    }
    let toast = open.record();
    assert!(
        toast
            .text
            .starts_with("The narration could not be transcribed.")
    );
    assert!(open.toast().text.starts_with("Annotation ready."));
    let desk = open.outside.desk();
    assert_eq!(desk.written.len(), 2);
    assert_eq!(desk.copied.as_deref(), Some("Said: nothing"));
}

#[gpui::test]
fn makes_one_of_a_video_only_while_it_is_on(cx: &mut TestAppContext) {
    let mut open = open(says("A video."), |_| {}, cx);
    let click = VideoClick {
        t_ms: 5,
        x: 0.5,
        y: 0.25,
    };
    let import = |open: &mut Open| {
        open.annotate.update(open.cx, |it, cx| {
            it.import_video("/video.mp4".into(), vec![click], cx);
        });
    };
    import(&mut open);
    assert!(open.toast().text.starts_with("Annotation ready."));
    open.phase(Phase::Idle);
    assert_eq!(open.outside.desk().videos[0].clicks[0].t_ms, 5);

    set(&open.store, vec![("privacy_mode", true.into())]);
    open.until("privacy", |open| {
        let private = |it: &Annotate, _: &_| it.choices.as_ref().is_some_and(|it| it.private);
        open.annotate.read_with(open.cx, private).then_some(())
    });
    open.annotate.update(open.cx, |it, cx| it.toggle(cx));
    let said = open.toast();
    assert_eq!(said.text, "Show is paused while Privacy Mode is on.");
    set(&open.store, vec![("annotate_enabled", false.into())]);
    open.until("it is off", |open| {
        let desk = open.outside.desk();
        (desk.held.last() == Some(&Hold::Keys(AnnotateKeys::default()))).then_some(())
    });
    open.annotate.update(open.cx, |it, cx| it.toggle(cx));
    import(&mut open);
    open.phase(Phase::Idle);
    assert!(open.outside.desk().recordings.is_empty());
    assert_eq!(open.outside.desk().videos.len(), 1);
}
