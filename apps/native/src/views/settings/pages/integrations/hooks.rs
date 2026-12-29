use anlg_automation_runtime::AutomationRunRecord;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::{Number, guide, labelled, number_field, number_in, off};
use crate::{
    i18n::tr,
    ui::{
        components::{TEXT_XS, icon, text_button},
        theme::theme,
    },
    views::{
        automations::kit::last_run,
        settings::{
            SettingsView,
            form::{FieldLook, Form, chosen, set_all},
        },
    },
};

const ON: &str = "external_hooks_enabled";
const TIMEOUT: &str = "hook_timeout_seconds";
type Command = (&'static str, fn() -> SharedString);
const COMMANDS: [Command; 4] = [
    ("hook_before_meeting", || {
        tr("When a meeting starts recording")
    }),
    ("hook_after_meeting", || {
        tr("When a meeting stops recording")
    }),
    ("hook_before_dictation", || tr("When a dictation starts")),
    ("hook_after_dictation", || {
        tr("When a dictation ends (its text on standard input)")
    }),
];

pub fn section(form: &mut Form) -> AnyElement {
    let danger = theme(form.window).danger;
    let warning = div()
        .flex()
        .items_start()
        .gap(px(6.))
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(danger)
        .child(
            icon("AlertCircleIcon", px(14.), danger)
                .mt(px(1.))
                .flex_shrink_0(),
        )
        .child(div().min_w_0().child(tr("These commands run on your computer with your permissions, and can read, change or send anything you can. Only add commands you wrote or trust.")));
    let mut rows = vec![
        warning.into_any_element(),
        form.toggle(
            "hooks",
            ON,
            Some(tr("Each command runs in your system shell. A command that runs longer than the time limit is stopped, with everything it started.")),
        ),
    ];
    if form.settings.is_on(ON) {
        rows.push(commands(form));
    }
    let guide = guide("hooks-guide", "agents/hooks.mdx", form.window).into_any_element();
    form.section_with(tr("Hooks"), None, Some(guide), rows)
}

fn limit(settings: &crate::store::Settings) -> Number {
    Number {
        id: TIMEOUT,
        label: tr("Time limit (seconds)"),
        value: settings.number(TIMEOUT),
        least: 1,
        most: 600,
        wrong: tr("Use 1 to 600 seconds."),
    }
}

fn save(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(limit) = number_in(view, &limit(&chosen(cx)), cx) else {
        return;
    };
    let mut values: Vec<_> = COMMANDS
        .iter()
        .map(|(key, _)| (*key, view.typed_in(key, cx).into()))
        .collect();
    values.push((TIMEOUT, limit.into()));
    set_all(values, cx);
    view.said(tr("Hooks saved"), cx);
}

fn commands(form: &mut Form) -> AnyElement {
    let settings = form.settings.clone();
    let mut fields = Vec::new();
    for (key, label) in COMMANDS {
        let example = if key == "hook_after_dictation" {
            "~/bin/save-dictation.sh"
        } else {
            ""
        };
        let look = FieldLook::new(label(), example);
        let field = form.entry(key, &settings.text(key), look, save);
        fields.push(labelled(label(), None, form.window).child(field));
    }
    let limit = limit(&settings);
    let can = number_in(form.view, &limit, form.cx).is_some();
    let limit = number_field(form, limit, save);
    let store = text_button("save-hooks", tr("Save"), form.window);
    let store = off(store, !can).when(can, |view| {
        view.on_click(form.cx.listener(|view, _, _, cx| save(view, cx)))
    });
    let last = settings.text("external_hooks_last_run");
    let last = serde_json::from_str::<AutomationRunRecord>(&last).ok();
    let last = last.map(|run| last_run(&run, form.window));
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(form.note(tr("Commands get LIBRELOG_EVENT, and LIBRELOG_MEETING_ID and LIBRELOG_MEETING_TITLE for meetings or LIBRELOG_APP for dictations. Leave a field empty to run nothing. Librelog doesn't wait for them, and never runs them for sensitive meetings.")))
        .children(fields)
        .child(limit)
        .child(div().flex().child(store))
        .children(last)
        .into_any_element()
}
