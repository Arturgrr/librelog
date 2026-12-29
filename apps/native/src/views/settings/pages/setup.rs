//! The optional steps of the first setup, made of the same rows as the pages.

use gpui::{AnyElement, div, prelude::*, px};

use super::{
    super::{
        ai::Picks,
        form::Form,
        keys::{DICTATION, Mode, SHORTCUTS, Shortcut, read},
        recorder::keycaps,
    },
    system_keys,
};
use crate::{
    i18n::tr, models::For, permissions::asks_for_screen, ui::theme::theme,
    views::permission_blocks as allow,
};

pub fn meetings(form: &mut Form) -> Vec<AnyElement> {
    vec![
        form.switch(
            "setup-auto-summary",
            tr("Summarize automatically"),
            "auto_summary",
            Some(tr("As soon as the recording ends and is transcribed.")),
        ),
        form.switch(
            "setup-notify",
            tr("Tell me when a meeting starts"),
            "notification_detect",
            Some(tr(
                "When a call app uses the microphone. Nothing is recorded until you click.",
            )),
        ),
        form.note(tr("You can change this later in Settings › AI notes.")),
    ]
}

pub fn dictation(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![
        explanation(form),
        form.switch(
            "setup-dictation",
            tr("Turn on dictation"),
            "dictation_enabled",
            Some(tr("You can change this later in Settings › Dictation.")),
        ),
    ];
    if !form.settings.is_on("dictation_enabled") {
        return rows;
    }
    let mut blocks = vec![allow::microphone(
        tr("Let Librelog hear what you dictate"),
        form.window,
        form.cx,
    )];
    if cfg!(target_os = "macos") {
        blocks.push(allow::accessibility(
            tr("Librelog can type for you"),
            tr("Let Librelog type into other apps"),
            form.window,
            form.cx,
        ));
    }
    rows.push(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(blocks)
            .into_any_element(),
    );
    rows.push(form.shortcuts([Shortcut::of(DICTATION)]));
    rows.push(form.model("setup-dictation-speech", Picks::Speech(For::Dictation)));
    rows.push(form.switch(
        "setup-cleanup",
        tr("Clean up with AI"),
        "dictation_cleanup",
        Some(tr("Removes hesitations and fixes punctuation.")),
    ));
    rows
}

/// The keys of dictation and how they are pressed.
fn explanation(form: &mut Form) -> AnyElement {
    let colors = theme(form.window);
    let bindings = read(Shortcut::of(DICTATION), &form.settings);
    let mut keys = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .gap_y_1()
        .child(tr("Your dictation shortcut:"));
    for (at, binding) in bindings.list.iter().enumerate() {
        if at > 0 {
            keys = keys.child(div().text_color(colors.text_muted).child(tr("or")));
        }
        keys = keys.child(keycaps(&binding.shortcut, form.window));
    }
    let mode = bindings.list.first().and_then(|it| it.mode);
    let how = match mode.unwrap_or_default() {
        Mode::DoubleTap => tr(
            "Press the key twice quickly to start, speak, then press it once to finish. Your words are typed where your cursor is.",
        ),
        Mode::Tap => tr(
            "Press the shortcut to start, speak, then press it again to finish. Your words are typed where your cursor is.",
        ),
        Mode::Hold | Mode::HoldOrDoubleTap => tr(
            "Hold the shortcut while you speak, then release it. Your words are typed where your cursor is.",
        ),
    };
    let change = if cfg!(target_os = "linux") {
        tr(
            "On Wayland, your desktop asks you to approve Librelog's shortcut and may choose other keys. You can change the shortcut in Settings › Dictation.",
        )
    } else {
        tr("You can change the shortcut in Settings › Dictation.")
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(px(14.))
        .line_height(px(20.))
        .child(keys)
        .child(div().text_color(colors.text_muted).child(how))
        .child(form.note(change))
        .into_any_element()
}

pub fn capture(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![system_keys::captures(
        form,
        "setup-captures",
        tr("Turn on screenshots and recordings"),
        tr("You can change this later in Settings › Captures."),
    )];
    if !form.settings.is_on("capture_enabled") {
        return rows;
    }
    if asks_for_screen() {
        rows.push(allow::screen(form.window, form.cx));
    }
    let first = ["capture_shortcut_area", "capture_shortcut_record"];
    rows.push(form.shortcuts(SHORTCUTS.iter().filter(|it| first.contains(&it.key))));
    rows.extend(system_keys::switch(form));
    if cfg!(target_os = "linux") {
        rows.push(form.note(tr(
            "Your desktop asks before each capture, in its own dialog.",
        )));
    }
    rows
}

pub fn annotate(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![form.switch(
        "setup-annotate",
        tr("Enable Show"),
        "annotate_enabled",
        Some(tr("You can change this later in Settings › Show.")),
    )];
    if !form.settings.is_on("annotate_enabled") {
        return rows;
    }
    if asks_for_screen() {
        rows.push(allow::screen(form.window, form.cx));
    }
    rows.push(form.shortcuts(SHORTCUTS.iter().filter(|it| it.key == "annotate_shortcut")));
    rows.push(form.model("setup-annotate-speech", Picks::Speech(For::Annotate)));
    rows
}
