use super::*;
use crate::{
    float::{self, Floating, bar::Bar},
    preferences::preferences,
    store::Settings,
};

fn setting(cx: &VisualTestContext, key: &str) -> bool {
    cx.read(|cx| {
        let settings: Rc<Settings> = preferences(cx).read(cx).settings();
        settings.is_on(key)
    })
}

fn floating(cx: &VisualTestContext) -> Entity<Floating> {
    cx.read(|cx| float::floating(cx).unwrap())
}

fn shown(cx: &VisualTestContext) -> bool {
    floating(cx).read_with(cx, |it, _| it.shown())
}

fn expanded(cx: &VisualTestContext) -> bool {
    floating(cx).read_with(cx, |it, cx| it.shape(cx).expanded)
}

#[gpui::test]
fn the_floating_bar_shows_over_other_apps_and_opens_the_transcript(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    cx.update(|window, cx| {
        window.activate_window();
        float::install(None, cx);
        preferences(cx).update(cx, |it, cx| {
            it.set(
                [(float::SHOWN, true), ("live_caption_minimized", false)]
                    .map(|(key, on)| (key, on.into())),
                cx,
            );
        });
    });
    let (say, lines) = std::sync::mpsc::channel();
    choose_live(&store, &serve_live(lines).unwrap());
    let _note = write_note(cx, &store, &shell, "First", "a");
    click(cx, "record");
    wait_for_phase(cx, Phase::Recording);
    until(cx, "it to listen", |cx| {
        let pins = floating(cx).read_with(cx, |it, cx| it.shape(cx).pins);
        pins.then_some(())
    });
    // Each meeting starts with the transcript shut, and in front of the app
    // there is no bar.
    assert!(setting(cx, "live_caption_minimized"));
    assert!(!shown(cx));
    cx.deactivate_window();
    until(cx, "the bar", |cx| shown(cx).then_some(()));
    assert!(!expanded(cx));

    let of = floating(cx);
    let (_, bar) = cx.cx.add_window_view(|_, cx| Bar::new(of, cx));
    say.send(say_live("Good morning everyone.", 0., true))
        .unwrap();
    say.send(say_live("Shall we", 0.5, false)).unwrap();
    until(bar, "what was said", |cx| {
        let said = floating(cx).read_with(cx, |it, _| {
            let said = it.bubbles().iter().map(|it| it.text.to_string());
            said.collect::<Vec<_>>().join(" ")
        });
        (said == "Good morning everyone. Shall we").then_some(())
    });
    assert!(bar.debug_bounds("float-transcript").is_none());
    let hover = bar.debug_bounds("float-pause").unwrap().center();
    bar.simulate_mouse_move(hover, None, Modifiers::default());
    until(bar, "the transcript", |cx| {
        cx.debug_bounds("float-transcript")
    });
    // It shuts when the pointer leaves, unless it is pinned.
    click(bar, "float-pin");
    assert!(!setting(bar, "live_caption_minimized"));
    floating(bar).update(bar, |it, cx| it.hover(false, cx));
    bar.executor().advance_clock(Duration::from_secs(1));
    bar.run_until_parked();
    assert!(expanded(bar));
    click(bar, "float-pin");
    assert!(!expanded(bar));

    click(bar, "float-mute");
    assert!(bar.read(|cx| recorder(cx).read(cx).muted()));
    click(bar, "float-hide");
    until(bar, "the bar to go", |cx| (!shown(cx)).then_some(()));
    assert!(!setting(bar, float::SHOWN));
    click(bar, "float-stop");
    wait_for_phase(bar, Phase::Idle);
}
