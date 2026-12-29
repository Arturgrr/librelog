//! Hands ⌘⇧3, ⌘⇧4 and ⌘⇧5 of macOS to the app.

use gpui::{AnyElement, SharedString, div, prelude::*};

use super::super::form::{Form, set};
use crate::{
    capture::{system_keys, turn_captures_off},
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, text_button},
        theme::{radius, theme},
    },
};

const KEYBOARD_SETTINGS: &str = "x-apple.systempreferences:com.apple.Keyboard-Settings.extension";

/// The switch of the captures, which gives macOS its shortcuts back.
pub fn captures(
    form: &mut Form,
    id: &'static str,
    title: SharedString,
    description: SharedString,
) -> AnyElement {
    let on = form.settings.is_on("capture_enabled");
    let busy = system_keys(form.cx).is_some_and(|keys| keys.read(form.cx).is_busy());
    form.switch_row(id, title, Some(description), on, !busy, |on, cx| {
        if on {
            set("capture_enabled", true, cx);
        } else {
            turn_captures_off(cx);
        }
    })
}

fn watch(form: &mut Form) {
    let Some(keys) = system_keys(form.cx).filter(|_| form.view.kept.system_keys.is_none()) else {
        return;
    };
    keys.update(form.cx, |keys, cx| keys.read(cx));
    let again = keys.clone();
    form.view.kept.system_keys = Some([
        form.cx.observe(&keys, |_, _, cx| cx.notify()),
        form.cx
            .observe_window_activation(form.window, move |_, window, cx| {
                if window.is_window_active() {
                    again.update(cx, |keys, cx| keys.read(cx));
                }
            }),
    ]);
}

pub fn switch(form: &mut Form) -> Option<AnyElement> {
    let keys = system_keys(form.cx)?;
    watch(form);
    let state = keys.read(form.cx);
    let (busy, problem, by_hand) = (state.is_busy(), state.problem(), state.need_a_hand(form.cx));
    let now = state.status().map(|_| {
        if state.are_replaced() {
            tr("macOS shortcuts: replaced by Librelog.")
        } else if state.are_off() {
            tr("macOS shortcuts: off.")
        } else {
            tr("macOS shortcuts: on.")
        }
    });
    let about = tr(
        "Turns off macOS's ⌘⇧3, ⌘⇧4 and ⌘⇧5 and uses them for Capture full screen, Capture area and Record screen (⌘⇧6 records a GIF). Turning this off gives them back to macOS.",
    );
    let about = now.map_or(about.clone(), |now| format!("{about} {now}").into());
    let on = form.settings.is_on("capture_replace_system_shortcuts");
    let change = keys.clone();
    let row = form.switch_row(
        "replace-system-shortcuts",
        tr("Replace the macOS screenshot shortcuts"),
        Some(about),
        on,
        !busy,
        move |on, cx| change.update(cx, |keys, cx| keys.replace(on, cx)),
    );
    let colors = theme(form.window);
    let by_hand = by_hand.then(|| {
        let button = |id: &'static str, label| {
            text_button(id, label, form.window).when(busy, |view| view.opacity(0.5))
        };
        let (check, keep) = (keys.clone(), keys.clone());
        div()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.border_base)
            .bg(colors.layer_1)
            .child(form.note(tr("macOS kept some of its screenshot shortcuts on. Open System Settings → Keyboard → Keyboard Shortcuts → Screenshots and turn the shortcuts off, then check again.")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        text_button(
                            "open-keyboard-settings",
                            tr("Open Keyboard Settings"),
                            form.window,
                        )
                        .on_click(|_, _, cx| cx.open_url(KEYBOARD_SETTINGS)),
                    )
                    .child(
                        button("check-system-shortcuts", tr("Check again"))
                            .on_click(move |_, _, cx| {
                                check.update(cx, |keys, cx| keys.check_again(cx));
                            }),
                    )
                    .child(
                        button("keep-system-shortcuts", tr("Keep the macOS shortcuts"))
                            .on_click(move |_, _, cx| {
                                keep.update(cx, |keys, cx| keys.replace(false, cx));
                            }),
                    ),
            )
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(row)
            .children(by_hand)
            .children(problem.map(|why| {
                div()
                    .id("system-shortcuts-trouble")
                    .a11y_status(why.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(why)
            }))
            .into_any_element(),
    )
}
