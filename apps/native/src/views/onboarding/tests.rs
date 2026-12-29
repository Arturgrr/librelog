use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{SAVED, Saved, Step, is_needed, steps};
use crate::{
    bridge::{
        Current, CurrentLibrary,
        tests::{Left, made},
    },
    flags,
    preferences::preferences,
    store::{Store, set_setting},
    views::{
        Shell,
        tests::{open, until},
    },
};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = until(cx, id, |cx| cx.debug_bounds(id)).center();
    cx.simulate_click(at, Default::default());
}

fn begin(shell: &Entity<Shell>, again: bool, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| shell.set_up(again, window, cx));
    // What a Mac asks for first is never given here.
    let setup = shell.read_with(cx, |shell, _| shell.setup().unwrap());
    setup.update(cx, |setup, cx| {
        if setup.step == Step::Permissions {
            setup.go_to(Step::Transcription, cx);
        }
    });
}

fn choose_models(cx: &mut VisualTestContext) {
    let store = cx.update(|_, cx| cx.global::<Store>().clone());
    store
        .block_on(|db| async move {
            set_setting(&db, "current_stt_provider", "deepgram".into()).await?;
            set_setting(&db, "current_stt_model", "nova-3".into()).await?;
            set_setting(&db, "current_llm_provider", "ollama".into()).await?;
            set_setting(&db, "current_llm_model", "tiny".into()).await
        })
        .unwrap();
}

#[gpui::test]
fn a_new_profile_is_set_up_and_welcomed(cx: &mut TestAppContext) {
    let (profile, _, shell, cx) = open(cx);
    cx.update(|_, cx| assert!(is_needed(cx)));
    begin(&shell, false, cx);
    // Without a model that transcribes, and stopped there again without the
    // one that writes.
    click(cx, "setup-without");
    until(cx, "the way back", |cx| cx.debug_bounds("setup-back"));
    let saved: Saved = flags::get(profile.path(), SAVED).unwrap();
    assert!(saved.without_speech);
    assert_eq!(saved.step, Some(Step::Intelligence));

    flags::set(
        profile.path(),
        SAVED,
        Saved {
            step: Some(Step::Final),
            without_speech: true,
        },
    )
    .unwrap();
    begin(&shell, false, cx);
    until(cx, "the way back", |cx| cx.debug_bounds("setup-back"));
    choose_models(cx);
    begin(&shell, false, cx);
    click(cx, "setup-finish");
    until(cx, "the end", |cx| {
        cx.debug_bounds("setup-finish").is_none().then_some(())
    });
    cx.update(|_, cx| assert!(!is_needed(cx)));
    let title: String = cx
        .update(|_, cx| cx.global::<Store>().clone())
        .block_on(|db| async move {
            sqlx::query_scalar("SELECT title FROM sessions")
                .fetch_one(db.pool())
                .await
        })
        .unwrap();
    assert_eq!(title, "Welcome to Librelog");
    until(cx, "the note", |cx| {
        let text = shell.read_with(cx, |shell, cx| shell.open_text(cx));
        text.filter(|text| text.contains("quick way"))
    });
}

#[gpui::test]
fn setting_up_again_goes_through_every_step(cx: &mut TestAppContext) {
    let (profile, _, shell, cx) = open(cx);
    choose_models(cx);
    begin(&shell, true, cx);
    // The programs of this computer may not answer, so the first two steps are
    // left by their name.
    until(cx, "the setup", |cx| cx.debug_bounds("setup-continue"));
    let setup = shell.read_with(cx, |shell, _| shell.setup().unwrap());
    setup.update(cx, |setup, cx| setup.go_to(Step::Meetings, cx));
    let last = steps().len();
    let from = steps()
        .iter()
        .position(|step| *step == Step::Meetings)
        .unwrap();
    for _ in from..last - 1 {
        click(cx, "setup-continue");
        cx.run_until_parked();
    }
    click(cx, "setup-finish");
    until(cx, "the end", |cx| {
        cx.debug_bounds("setup-finish").is_none().then_some(())
    });
    assert!(flags::get::<Saved>(profile.path(), SAVED).is_none());
}

#[gpui::test]
fn skipping_captures_turns_them_off(cx: &mut TestAppContext) {
    let (_profile, _, shell, cx) = open(cx);
    choose_models(cx);
    begin(&shell, true, cx);
    let setup = shell.read_with(cx, |shell, _| shell.setup().unwrap());
    if !steps().contains(&Step::Capture) {
        return;
    }
    setup.update(cx, |setup, cx| {
        preferences(cx).update(cx, |it, cx| it.set([("capture_enabled", true.into())], cx));
        setup.go_to(Step::Capture, cx);
    });
    click(cx, "setup-skip");
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert!(!preferences(cx).read(cx).settings().is_on("capture_enabled"));
    });
}

#[gpui::test]
fn the_library_of_the_current_app_is_offered_and_brought(cx: &mut TestAppContext) {
    let (_profile, store, shell, cx) = open(cx);
    begin(&shell, false, cx);
    until(cx, "the setup", |cx| cx.debug_bounds("setup-without"));
    assert!(cx.debug_bounds("bring-now").is_none());

    let left = made(Left::new());
    let library = Current::find(left.data.path());
    cx.update(|_, cx| cx.set_global(CurrentLibrary(library)));
    begin(&shell, false, cx);
    click(cx, "bring-now");
    until(cx, "the end", |cx| cx.debug_bounds("bring-done"));
    let titles: Vec<String> = store
        .block_on(|db| async move {
            sqlx::query_scalar("SELECT title FROM sessions")
                .fetch_all(db.pool())
                .await
        })
        .unwrap();
    assert_eq!(titles, ["Weekly"]);
}
