use gpui::{AnyElement, div, prelude::*};

use crate::{
    coding_agent::{Draft, SHORTCUT, prepare},
    i18n::tr,
    ui::components::text_button,
    views::settings::{form::Form, keys::Shortcut},
};

/// Where the coding agents are opened from, and the shortcut that speaks a task.
pub fn section(form: &mut Form) -> AnyElement {
    let open = text_button("coding-agent", tr("Open"), form.window)
        .on_click(|_, _, cx| prepare(Draft::default(), cx))
        .into_any_element();
    let shortcut = form.shortcuts(vec![Shortcut::of(SHORTCUT)]);
    let section = form.section_with(
        tr("Coding agent"),
        Some(tr("Run Claude Code, Codex or OpenCode inside Librelog, in a folder you choose. A note's menu opens it with that meeting.")),
        Some(open),
        vec![shortcut],
    );
    form.found("coding-agent", div().child(section))
}
