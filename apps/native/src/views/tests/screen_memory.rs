use super::*;
use crate::screen_history::{
    MemoryPhase, Moment, ReplayPhase, testing::FakeOutside as FakeHistory,
};

fn history(cx: &mut VisualTestContext) -> FakeHistory {
    cx.update(|_, cx| cx.global::<History>().0.clone())
}

fn moment(id: i64, title: &str, text: &str) -> Moment {
    let now = chrono::Utc::now().timestamp_millis();
    Moment {
        id,
        started_at: now - 1000 * id,
        ended_at: now,
        app: "Editor".into(),
        title: title.into(),
        site: String::new(),
        text: text.into(),
        has_picture: true,
    }
}

fn is_shown(cx: &mut VisualTestContext, what: &'static str, shown: bool) {
    until(cx, what, |cx| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        (cx.debug_bounds(what).is_some() == shown).then_some(())
    });
}

#[gpui::test]
fn what_was_on_screen_is_found_seen_and_deleted(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    let history = history(cx);
    click(cx, "nav-screen-memory");
    is_shown(cx, "turn-on-memory", true);
    history.desk().moments = vec![
        moment(1, "Budget", "The rent went up"),
        moment(2, "Trip", "Flights to Lisbon"),
    ];
    click(cx, "turn-on-memory");
    until(cx, "the switch", |_| {
        history.desk().memories.last()?.enabled.then_some(())
    });
    is_shown(cx, "moment-1", true);
    is_shown(cx, "moment-2", true);
    cx.simulate_input("");
    click(cx, "moment-2");
    is_shown(cx, "delete-moment", true);
    click(cx, "delete-moment");
    is_shown(cx, "moment-2", false);
    assert_eq!(history.desk().moments.len(), 1);

    click(cx, "pause-memory");
    until(cx, "the pause", |_| {
        let phase = history.desk().status.memory.phase;
        (phase == MemoryPhase::Held).then_some(())
    });
}

#[gpui::test]
fn the_sidebar_says_what_runs(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    let history = history(cx);
    assert!(cx.debug_bounds("memory-runs").is_none());
    assert!(cx.debug_bounds("replay-runs").is_none());
    history.turns(|status| {
        status.memory.phase = MemoryPhase::Held;
        status.replay.phase = ReplayPhase::On;
    });
    is_shown(cx, "memory-runs", true);
    is_shown(cx, "replay-runs", true);
}
