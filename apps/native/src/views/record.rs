use std::time::Duration;

use gpui::{App, Div, Entity, SharedString, Stateful, Window, div, prelude::*, px};

use super::overlays::Overlays;
use crate::{
    i18n::tr,
    recorder::{LEVELS, Phase, Recorder, recorder},
    ui::{
        a11y::{Accessible, toggled},
        components::{TEXT, TEXT_XS, button, icon, icon_button, mono},
        theme::{radius, theme},
    },
};

pub fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Starts recording into the note, or says why not.
pub fn start(note: String, overlays: &Entity<Overlays>, cx: &mut App) {
    let recorder = recorder(cx);
    if recorder.read(cx).phase() == Phase::Idle {
        recorder.update(cx, |recorder, cx| recorder.start(note, cx));
    } else {
        say_busy(overlays, cx);
    }
}

pub fn say_busy(overlays: &Entity<Overlays>, cx: &mut App) {
    overlays.update(cx, |overlays, cx| {
        overlays.say_failed(tr("Another recording is still running"), cx);
    });
}

fn level(recorder: &Recorder, window: &Window) -> Div {
    let colors = theme(window);
    div()
        .h_4()
        .flex()
        .items_center()
        .gap(px(2.))
        .children((0..LEVELS).map(|bar| {
            let on = bar < recorder.level();
            div()
                .w(px(2.))
                .h(px(if on { 6. + 2. * f32::from(bar) } else { 4. }))
                .rounded(radius::FULL)
                .bg(if on {
                    colors.danger
                } else {
                    colors.border_strong
                })
        }))
}

/// What a note has at its top to record into it.
pub fn controls(note: &str, overlays: &Entity<Overlays>, window: &Window, cx: &App) -> Div {
    let colors = theme(window);
    let recorder = recorder(cx);
    let now = recorder.read(cx);
    let row = div().flex().flex_shrink_0().items_center().gap_1();
    if !now.holds(note) {
        let (note, overlays) = (note.to_owned(), overlays.clone());
        let busy = now.phase() != Phase::Idle;
        return row.child(
            button("record", tr("Record"), "AudioWaveformIcon", window)
                .debug_selector(|| "record".into())
                .when(busy, |view| view.opacity(0.6))
                .on_click(move |_, _, cx| start(note.clone(), &overlays, cx)),
        );
    }
    let status = match now.phase() {
        Phase::Saving => Some(tr("Saving…")),
        Phase::Starting => Some(tr("Starting…")),
        _ => None,
    };
    if let Some(status) = status {
        return row.child(
            div()
                .id("record-status")
                .a11y_status(status.clone(), false)
                .text_size(TEXT)
                .text_color(colors.text_muted)
                .child(status),
        );
    }
    let act = |run: fn(&mut Recorder, &mut gpui::Context<Recorder>)| {
        let recorder = recorder.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| recorder.update(cx, run)
    };
    let (paused, muted) = (now.paused(), now.muted());
    row.child(
        div()
            .mr_1()
            .flex()
            .items_center()
            .gap_2()
            .when(!paused, |view| view.child(level(now, window)))
            .when(paused, |view| {
                view.child(
                    div()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(tr("Paused")),
                )
            })
            .child(mono(clock(now.elapsed())).text_color(colors.text_muted)),
    )
    .child(
        icon_button(
            "record-mute",
            if muted {
                tr("Unmute your microphone")
            } else {
                tr("Mute your microphone")
            },
            if muted { "MicOff01Icon" } else { "Mic01Icon" },
            window,
        )
        .aria_toggled(toggled(muted))
        .when(muted, |view| view.bg(colors.overlay_pressed))
        .on_click(act(Recorder::toggle_mute)),
    )
    .child(
        icon_button(
            "record-pause",
            if paused {
                tr("Resume recording")
            } else {
                tr("Pause recording")
            },
            if paused { "PlayIcon" } else { "PauseIcon" },
            window,
        )
        .aria_toggled(toggled(paused))
        .on_click(act(Recorder::toggle_pause)),
    )
    .child(
        button("record-stop", tr("Stop"), "SquareIcon", window)
            .debug_selector(|| "record-stop".into())
            .on_click(act(Recorder::stop)),
    )
}

/// What the sidebar shows while something records, whatever is on screen.
pub fn sidebar_row(title: SharedString, rail: bool, window: &Window, cx: &App) -> Stateful<Div> {
    let colors = theme(window);
    let recorder = recorder(cx);
    let now = recorder.read(cx);
    let recording = now.phase() == Phase::Recording && !now.paused();
    let dot = div()
        .size_4()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .child(div().size_2().rounded(radius::FULL).bg(if recording {
            colors.danger
        } else {
            colors.icon_muted
        }));
    div()
        .id("nav-recording")
        .debug_selector(|| "nav-recording".into())
        .a11y_button(format!("{}: {title}", tr("Recording")))
        .h_7()
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_2()
        .px(px(6.))
        .rounded(radius::SM)
        .bg(colors.layer_2)
        .text_size(TEXT)
        .cursor_pointer()
        .when(rail, |view| view.justify_center())
        .child(dot)
        .when(!rail, |view| {
            view.child(div().min_w_0().flex_1().truncate().child(title))
                .child(mono(clock(now.elapsed())).text_color(colors.text_muted))
                .when(now.phase() == Phase::Recording, |view| {
                    let recorder = recorder.clone();
                    view.child(
                        div()
                            .id("nav-recording-stop")
                            .a11y_button(tr("Stop recording"))
                            .size_5()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius::SM)
                            .hover(|view| view.bg(colors.overlay_hover))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                recorder.update(cx, Recorder::stop);
                            })
                            .child(icon("SquareIcon", px(12.), colors.icon_base)),
                    )
                })
        })
}
