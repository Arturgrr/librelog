//! Tells the commands and the webhooks of the person what happens to a note.

use anlg_hooks::user::{HookContext, HookTrigger, run_hook};
use anlg_local_api::webhooks::{EVENT_MEETING_COMPLETED, EVENT_NOTE_ENHANCED, dispatch_event};
use gpui::App;

use crate::{
    recorder::{Phase, recorder},
    store::Store,
};

pub fn install(cx: &mut App) {
    let mut before = Phase::Idle;
    cx.observe(&recorder(cx), move |recorder, cx| {
        let recorder = recorder.read(cx);
        let phase = std::mem::replace(&mut before, recorder.phase());
        if phase == Phase::Idle
            && before == Phase::Starting
            && let Some(note) = recorder.note().map(str::to_owned)
        {
            run(HookTrigger::BeforeMeeting, note, cx);
        }
    })
    .detach();
}

fn run(trigger: HookTrigger, note: String, cx: &App) {
    let context = HookContext {
        meeting_id: Some(note),
        ..Default::default()
    };
    drop(
        cx.global::<Store>()
            .spawn(move |db| async move { run_hook(db.pool(), trigger, context).await }),
    );
}

fn dispatch(event: &'static str, note: String, cx: &App) {
    drop(cx.global::<Store>().spawn(move |db| async move {
        if let Err(error) = dispatch_event(db.pool(), event, &note).await {
            tracing::warn!(error, event, "the webhooks were not told");
        }
    }));
}

/// A meeting ended and what was said in it is written.
pub fn meeting_ended(note: &str, cx: &App) {
    dispatch(EVENT_MEETING_COMPLETED, note.to_owned(), cx);
    run(HookTrigger::AfterMeeting, note.to_owned(), cx);
}

pub fn summary_written(note: &str, cx: &App) {
    dispatch(EVENT_NOTE_ENHANCED, note.to_owned(), cx);
}
