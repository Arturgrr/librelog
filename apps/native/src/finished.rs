//! What tells the person that a transcript or a summary is ready: a sound, a
//! notice when they are in another app, and the icon asking for attention.

use std::time::Duration;

use gpui::App;

use crate::{
    calls::about_note,
    chime,
    i18n::{fill, tr},
    lock::is_app_locked,
    main_window, notices,
    preferences::preferences,
    store::{self, Store},
    summarizer::{SummarizerEvent, summarizer},
    transcriber::{TranscriberEvent, transcriber},
};

const SHOWN_FOR: Duration = Duration::from_secs(15);

pub fn install(cx: &mut App) {
    cx.subscribe(&transcriber(cx), |_, event, cx| {
        if let TranscriberEvent::Done { .. } = event {
            chime::play_chosen(cx);
        }
    })
    .detach();
    cx.subscribe(&summarizer(cx), |_, event, cx| {
        if let SummarizerEvent::Written { note, .. } = event {
            chime::play_chosen(cx);
            // The window that wrote it may be the one that is asked.
            let note = note.clone();
            cx.defer(move |cx| summary_is_ready(note, cx));
        }
    })
    .detach();
}

fn summary_is_ready(note: String, cx: &mut App) {
    if !main_window::is_away(cx) {
        return;
    }
    let settings = preferences(cx).read(cx).settings();
    if settings.is_on("notification_disabled") {
        return;
    }
    if settings.is_on("notification_bounce")
        && settings.is_on("show_app_in_dock")
        && let Some(main) = main_window::window(cx)
    {
        let _ = main.update(cx, |_, window, _| window.request_attention());
    }
    if !settings.is_on("notification_summary_complete") {
        return;
    }
    let title = cx.global::<Store>().spawn({
        let note = note.clone();
        |db| async move { store::title_of(&db, &note).await }
    });
    cx.spawn(async move |cx| {
        let title = title.await.ok().and_then(Result::ok).unwrap_or_default();
        cx.update(|cx| {
            let text = if title.trim().is_empty() || is_app_locked(cx) {
                tr("Your summary is ready.")
            } else {
                fill(tr("\"{title}\" is ready to read."), "title", title.trim())
            };
            let key = format!("summary-ready:{note}");
            let mut notice = about_note(key, &note, tr("Summary ready"), text, None);
            notice.lasts = Some(SHOWN_FOR);
            notices::show(notice, cx);
        });
    })
    .detach();
}
