use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anlg_global_shortcuts::CaptureAction;
use gpui::{Entity, TestAppContext};
use serde_json::{Value, json};

use super::{
    Act, Day, HistoryNews, MemoryPhase, Moment, ScreenHistory, Toast, install, screen_history,
    testing::FakeOutside,
};
use crate::{
    annotate,
    audio::testing::{Answer, FakeSound, serve_model},
    models::{self, testing::FakeComputer},
    recorder,
    store::{self, Store},
    summarizer, transcriber,
};

struct Open<'a> {
    _folder: tempfile::TempDir,
    store: Store,
    outside: FakeOutside,
    history: Entity<ScreenHistory>,
    toasts: Arc<Mutex<Vec<Toast>>>,
    cx: &'a mut TestAppContext,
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
    let toasts = Arc::<Mutex<Vec<Toast>>>::default();
    let history = cx.update(|cx| {
        cx.set_global(store.clone());
        let keys: store::Keys = Arc::new(|_| Ok(None));
        crate::preferences::install(cx).unwrap();
        models::install(FakeComputer::default().found(), cx).unwrap();
        recorder::install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
        let desk = annotate::testing::FakeOutside::default();
        annotate::install(keys.clone(), |_, messages| desk.listen(messages), cx).unwrap();
        transcriber::install(keys.clone(), cx).unwrap();
        summarizer::install(keys, cx).unwrap();
        install(|_, messages| outside.listen(messages), cx).unwrap();
        let (history, toasts) = (screen_history(cx).unwrap(), toasts.clone());
        cx.subscribe(&history, move |_, event, _| {
            if let HistoryNews::Notice(toast) = event {
                toasts.lock().unwrap().push(toast.clone());
            }
        })
        .detach();
        history
    });
    Open {
        _folder: folder,
        store,
        outside,
        history,
        toasts,
        cx,
    }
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

    /// Changes the settings and waits for what both are told to agree.
    fn change(&mut self, settings: Vec<(&'static str, Value)>, replay: bool, memory: bool) {
        set(&self.store, settings);
        self.until("the settings", |open| {
            let desk = open.outside.desk();
            let told = (desk.replays.last()?.enabled, desk.memories.last()?.enabled);
            (told == (replay, memory)).then_some(())
        });
    }

    fn toast(&mut self) -> Toast {
        self.until("a notice", |open| {
            let mut toasts = open.toasts.lock().unwrap();
            (!toasts.is_empty()).then(|| toasts.remove(0))
        })
    }
}

fn both() -> Vec<(&'static str, Value)> {
    vec![
        ("replay_enabled", true.into()),
        ("screen_memory_enabled", true.into()),
    ]
}

fn moment(id: i64, started_at: i64) -> Moment {
    Moment {
        id,
        started_at,
        ended_at: started_at,
        app: "Editor".into(),
        title: "Budget".into(),
        site: String::new(),
        text: "The rent went up".into(),
        has_picture: true,
    }
}

#[gpui::test]
fn nothing_is_kept_until_the_person_turns_it_on(cx: &mut TestAppContext) {
    let mut open = open(Vec::new(), cx);
    open.cx.run_until_parked();
    {
        let desk = open.outside.desk();
        // The limits still delete what is old.
        assert_eq!((desk.replays.len(), desk.memories.len()), (1, 1));
        assert!(!desk.replays[0].enabled && !desk.memories[0].enabled);
        assert!(desk.held.is_empty());
    }
    open.change(both(), true, true);
    assert_eq!(
        open.history
            .read_with(open.cx, |it, _| it.status().memory.phase),
        MemoryPhase::On
    );
}

#[gpui::test]
fn privacy_mode_and_a_list_that_cannot_be_read_stop_both(cx: &mut TestAppContext) {
    let mut settings = both();
    settings.push(("replay_shortcut", "Alt+KeyR".into()));
    let mut open = open(settings, cx);
    open.change(Vec::new(), true, true);
    open.change(vec![("privacy_mode", true.into())], false, false);
    open.change(vec![("privacy_mode", false.into())], true, true);
    for list in ["dictation_context_exclusions", "screen_history_exclusions"] {
        open.change(vec![(list, "not a list".into())], false, false);
        open.change(vec![(list, "".into())], true, true);
    }
    // The keys stay taken, so that they do nothing else meanwhile.
    let held = open.outside.desk().held.clone();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].replay, ["Alt+KeyR"]);
}

#[gpui::test]
fn both_leave_out_what_either_list_has(cx: &mut TestAppContext) {
    let mut settings = both();
    settings.extend([
        (
            "dictation_context_exclusions",
            json!({ "apps": ["Bank", "Chat"], "websites": [] })
                .to_string()
                .into(),
        ),
        (
            "screen_history_exclusions",
            json!({ "apps": ["Chat", "Diary"], "websites": ["health.example"] })
                .to_string()
                .into(),
        ),
        ("ai_language", "pt".into()),
        ("screen_memory_keep_days", 3.into()),
        ("screen_memory_max_mb", 512.into()),
    ]);
    let open = open(settings, cx);
    let desk = open.outside.desk();
    let memory = desk.memories.last().unwrap();
    assert_eq!(memory.exclusions.apps, ["Bank", "Chat", "Diary"]);
    assert_eq!(memory.exclusions.websites, ["health.example"]);
    assert_eq!(memory.languages[0], "pt");
    assert_eq!((memory.keep_days, memory.most_mb), (3, 512));
    let replay = desk.replays.last().unwrap();
    assert_eq!(replay.exclusions, memory.exclusions);
}

#[gpui::test]
fn the_shortcuts_save_the_replay_and_pause_the_memory(cx: &mut TestAppContext) {
    let mut settings = both();
    settings.push(("annotate_enabled", true.into()));
    let mut open = open(settings, cx);
    open.outside.press(CaptureAction::Replay);
    let file = PathBuf::from("/replays/Replay.mp4");
    let toast = open.toast();
    assert_eq!(toast.text, "Replay saved");
    if annotate::available() {
        assert_eq!(
            toast.acts,
            [Act::Annotate(file.clone()), Act::Reveal(file.clone())]
        );
    }
    // It was moved since.
    let reveal = Act::Reveal(file);
    open.history
        .update(open.cx, |it, cx| it.act(reveal.clone(), cx));
    assert_eq!(open.toast().text, "The file is no longer available.");
    assert!(open.outside.desk().revealed.is_empty());

    open.outside.desk().refuses = Some("There is nothing to save yet.".into());
    open.outside.press(CaptureAction::Replay);
    assert!(open.toast().failed);

    for paused in [true, false] {
        open.outside.press(CaptureAction::Memory);
        open.until("the pause", |open| {
            let read = |it: &ScreenHistory, _: &_| it.status().memory.paused;
            (open.history.read_with(open.cx, read) == paused).then_some(())
        });
    }
}

#[gpui::test]
fn yesterday_gets_a_recap_only_from_the_model_chosen_for_it(cx: &mut TestAppContext) {
    let asked = Arc::<Mutex<Vec<String>>>::default();
    let heard = asked.clone();
    let address = serve_model(move |question| {
        heard.lock().unwrap().push(question.to_string());
        Answer::Write("# Budget\n\nThe rent".into())
    });
    let outside = FakeOutside::default();
    let day = Day::ago(1);
    outside.desk().moments = vec![moment(1, day.from + 60_000)];
    let mut settings = both();
    settings.extend([
        (
            "ai_provider:llm:custom",
            json!({ "base_url": address.unwrap(), "api_key": "key" }),
        ),
        ("current_llm_provider", "custom".into()),
        ("current_llm_model", "tiny".into()),
        ("screen_memory_daily_recap", true.into()),
    ]);
    let mut open = open_with(outside, settings, cx);
    for _ in 0..5 {
        open.cx.executor().advance_clock(super::recap::EVERY);
        open.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(open.outside.desk().recaps.is_empty());
    assert!(asked.lock().unwrap().is_empty());

    set(
        &open.store,
        vec![
            ("screen_memory_recap_provider", "custom".into()),
            ("screen_memory_recap_model", "tiny".into()),
        ],
    );
    let recap = open.until("the recap", |open| {
        open.cx.executor().advance_clock(super::recap::EVERY);
        open.outside.desk().recaps.first().cloned()
    });
    assert_eq!((recap.day, recap.model), (day.name(), "custom/tiny".into()));
    assert_eq!(recap.text, "# Budget\n\nThe rent");
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(asked.lock().unwrap()[0].contains("The rent went up"));
}
