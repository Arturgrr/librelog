use gpui::{
    AnyElement, App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, Render,
    SharedString, Window, div, prelude::*, px,
};

use super::super::{
    Content, SettingsView,
    form::{FieldLook, Form},
    index,
    keys::{Group, Mode, SHORTCUTS, Shortcut, conflict, read, usual},
    recorder::{Slot, keycaps},
};
use crate::{
    i18n::{fill, tr, tr_in},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, chip, floating, icon, text_button},
        theme::{MEDIUM, radius, theme},
    },
    views::settings::{Page, open_settings},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Filter {
    #[default]
    All,
    Changed,
    Unset,
    Conflict,
}

pub fn page(form: &mut Form) -> Content {
    let words = index::fold(&form.view.typed_in("search-shortcuts", form.cx));
    let sought = form.view.keys_sought.clone();
    let filter = form.view.kept.shortcuts;
    let settings = form.settings.clone();
    let shown: Vec<_> = SHORTCUTS
        .iter()
        .filter(|shortcut| {
            let text = format!("{} {}", index::title(shortcut.id), (shortcut.description)());
            let state = read(shortcut, &settings);
            index::fold(&text).contains(&words)
                && sought.as_ref().is_none_or(|keys| state.has(keys))
                && match filter {
                    Filter::All => true,
                    Filter::Changed => !state.are_usual(&usual(shortcut)),
                    Filter::Unset => state.list.is_empty(),
                    Filter::Conflict => conflict(shortcut, &settings).is_some(),
                }
        })
        .collect();
    let mut body = vec![search(form)];
    if shown.is_empty() {
        let text = if filter == Filter::Conflict {
            tr("No shortcuts in conflict.")
        } else {
            tr("No shortcuts found.")
        };
        body.push(
            div()
                .py_10()
                .flex()
                .justify_center()
                .text_size(px(14.))
                .text_color(theme(form.window).text_muted)
                .child(text)
                .into_any_element(),
        );
    }
    for (group, name) in [
        (Group::General, tr("General")),
        (Group::Meetings, tr("Notes and meetings")),
        (Group::Dictation, tr("Dictation")),
        (Group::Captures, tr("Captures")),
        (Group::Annotate, tr("Show")),
        (Group::Assistant, tr("Assistant")),
    ] {
        let of_group: Vec<_> = shown
            .iter()
            .copied()
            .filter(|shortcut| shortcut.group == group)
            .collect();
        if !of_group.is_empty() {
            let rows = form.shortcuts(of_group);
            let reach = if group == Group::General {
                tr("Work while Librelog is in front.")
            } else {
                tr("Work in any app.")
            };
            body.push(form.section(name, Some(reach), vec![rows]));
        }
    }
    Content::new(tr("Shortcuts"), body).lead(tr("Every shortcut in Librelog. Click one to change it, use + to add alternatives (up to 6) and the switch to turn it off without losing its keys."))
}

/// The shortcuts of a feature on its own page.
pub fn group(
    form: &mut Form,
    title: SharedString,
    shortcuts: Vec<&'static Shortcut>,
) -> AnyElement {
    let rows = form.shortcuts(shortcuts);
    let all = text_button("all-shortcuts", tr("See all shortcuts"), form.window)
        .on_click(|_, _, cx| open_settings(Page::Shortcuts, None, cx))
        .into_any_element();
    form.section_with(title, None, Some(all), vec![rows])
}

fn search(form: &mut Form) -> AnyElement {
    let colors = theme(form.window);
    let text = form.entry(
        "search-shortcuts",
        "",
        FieldLook::new(tr("Search shortcuts..."), tr("Search shortcuts...")),
        |_, _| {},
    );
    let is_recording = form
        .view
        .recording
        .as_ref()
        .is_some_and(|recording| recording.slot == Slot::Search);
    let sought = form.view.keys_sought.clone();
    let keys = if is_recording {
        form.view
            .render_recording(tr("Keys to look for"), form.window, form.cx)
            .map(IntoElement::into_any_element)
    } else {
        Some(
            div()
                .id("search-by-keys")
                .debug_selector(|| "search-by-keys".into())
                .a11y_button(tr("Search by keys"))
                .map(|view| crate::ui::components::raise(view, form.window))
                .h_7()
                .px(px(11.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(radius::MD)
                .bg(colors.bg_button_neutral)
                .text_size(TEXT)
                .font_weight(MEDIUM)
                .cursor_pointer()
                .on_click(form.cx.listener(|view, _, window, cx| {
                    view.record_keys(Slot::Search, window, cx);
                }))
                .child(icon("Search01Icon", px(14.), colors.text_base))
                .child(match &sought {
                    Some(keys) => keycaps(keys, form.window).into_any_element(),
                    None => tr("Search by keys").into_any_element(),
                })
                .into_any_element(),
        )
    };
    let clear = sought.is_some().then(|| {
        text_button("clear-keys", tr("Clear"), form.window).on_click(form.cx.listener(
            |view, _, _, cx| {
                view.keys_sought = None;
                cx.notify();
            },
        ))
    });
    let conflicts = SHORTCUTS
        .iter()
        .filter(|shortcut| conflict(shortcut, &form.settings).is_some())
        .count();
    let filters = [
        (Filter::All, tr("All")),
        (Filter::Changed, tr_in("shortcuts", "Changed")),
        (Filter::Unset, tr("Without a shortcut")),
        (
            Filter::Conflict,
            if conflicts > 0 {
                fill(tr("In conflict ({0})"), "0", &conflicts.to_string())
            } else {
                tr("In conflict")
            },
        ),
    ];
    let mut chips = div().flex().flex_wrap().gap_2();
    for (filter, label) in filters {
        let is_on = form.view.kept.shortcuts == filter;
        chips = chips.child(
            chip(
                SharedString::from(format!("filter-{filter:?}")),
                label,
                is_on,
                form.window,
            )
            .on_click(form.cx.listener(move |view: &mut SettingsView, _, _, cx| {
                view.kept.shortcuts = filter;
                cx.notify();
            })),
        );
    }
    let overlays = form.view.overlays.clone();
    let explain = text_button("explain-modes", tr("How modes work"), form.window).on_click(
        move |_, window, cx| {
            overlays.update(cx, |overlays, cx| {
                let dialog = cx.new(|cx| Modes(cx.focus_handle()));
                overlays.open_dialog(dialog, window, cx);
            });
        },
    );
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(text.min_w(px(208.)).flex_1())
                .children(keys)
                .children(clear),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(chips)
                .child(explain),
        )
        .into_any_element()
}

/// How each mode starts and ends a dictation.
struct Modes(FocusHandle);

impl EventEmitter<DismissEvent> for Modes {}

impl Focusable for Modes {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.clone()
    }
}

type Spans = &'static [(f32, f32)];

/// When the key is down and when it records, on a tape from 0 to 100.
fn tape(mode: Mode) -> (Spans, Spans) {
    match mode {
        Mode::HoldOrDoubleTap => (
            &[(6., 34.), (48., 52.), (56., 60.), (88., 92.)],
            &[(6., 34.), (48., 52.), (56., 88.)],
        ),
        Mode::Hold => (&[(10., 70.)], &[(10., 70.)]),
        Mode::Tap => (&[(10., 14.), (72., 76.)], &[(10., 72.)]),
        Mode::DoubleTap => (&[(10., 14.), (20., 24.), (78., 82.)], &[(20., 78.)]),
    }
}

impl Render for Modes {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let lane = |spans: Spans, color: gpui::Hsla| {
            div()
                .relative()
                .h(px(6.))
                .children(spans.iter().map(move |(from, to)| {
                    div()
                        .absolute()
                        .h_full()
                        .left(gpui::relative(from / 100.))
                        .w(gpui::relative((to - from) / 100.))
                        .rounded(radius::FULL)
                        .bg(color)
                }))
        };
        let modes = Mode::ALL.map(|mode| {
            let (key, records) = tape(mode);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .child(div().font_weight(MEDIUM).child(mode.label()))
                        .child(
                            div()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(mode.caption()),
                        ),
                )
                .child(
                    div()
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .rounded(radius::MD)
                        .bg(colors.surface_raised_base)
                        .child(lane(key, colors.text_muted))
                        .child(lane(records, colors.danger)),
                )
        });
        floating(window)
            .id("modes")
            .a11y_dialog(tr("Shortcut modes"))
            .track_focus(&self.0)
            .w(px(420.))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .child(
                div()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(MEDIUM)
                            .child(tr("Shortcut modes")),
                    )
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .text_color(colors.text_muted)
                            .child(tr(
                                "The top line is the key, the bottom one is the recording.",
                            )),
                    ),
            )
            .children(modes)
    }
}
