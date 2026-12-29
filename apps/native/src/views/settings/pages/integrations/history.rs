use std::rc::Rc;

use anlg_agent_access::{
    AgentActivity, AgentActivityKind, ListAgentActivityInput, list_activity, undo_activity,
};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px, rgb};

use super::{Column, off, table, time_ago};
use crate::{
    annotate,
    i18n::{fill, tr},
    library::Live,
    store::{self, Store},
    ui::{
        components::{TEXT_XS, segment, segments, text_button},
        theme::{MEDIUM, is_dark, radius, theme},
    },
    views::settings::{SettingsView, form::Form},
};

const MOST: u32 = 100;

/// What an agent did, in the app's language. The MCP server writes it in English, and
/// a line it adds later shows as it wrote it.
pub fn describe(summary: &str) -> SharedString {
    match summary {
        "Read a transcript page" => return tr("Read a transcript page"),
        "Exported a meeting" => return tr("Exported a meeting"),
        "Marked a next step done" => return tr("Marked a next step done"),
        "Opened a next step again" => return tr("Opened a next step again"),
        "Added to a note" => return tr("Added to a note"),
        "Added a live note" => return tr("Added a live note"),
        "Proposed an item in a live meeting" => {
            return tr("Proposed an item in a live meeting");
        }
        "Moved a note out of its folder" => return tr("Moved a note out of its folder"),
        "Started recording" => return tr("Started recording"),
        "Paused the recording" => return tr("Paused the recording"),
        "Resumed the recording" => return tr("Resumed the recording"),
        "Stopped the recording" => return tr("Stopped the recording"),
        "Read an annotation" => return tr("Read an annotation"),
        "Replied to an annotation" => return tr("Replied to an annotation"),
        "Resolved an annotation" => return tr("Resolved an annotation"),
        "Opened an annotation again" => return tr("Opened an annotation again"),
        "Listed jobs" => return tr("Listed transcriptions"),
        _ => {}
    }
    if let Some((found, what)) = counted(summary) {
        let text = match what {
            "meetings" => Some(tr("Listed meetings: {found}")),
            "folders" => Some(tr("Listed folders: {found}")),
            "next steps" => Some(tr("Listed next steps: {found}")),
            "annotations" => Some(tr("Listed annotations: {found}")),
            "found" => Some(tr("Searched meetings: {found} found")),
            _ => None,
        };
        if let Some(text) = text {
            return fill(text, "found", found);
        }
    }
    // The longer ones first, for "Read" begins another.
    type Named = (&'static str, fn() -> SharedString);
    let named: [Named; 5] = [
        ("Created the note ", || tr("Created the note {name}")),
        ("Renamed a note to ", || tr("Renamed a note to {name}")),
        ("Moved a note to ", || tr("Moved a note to {name}")),
        ("Read the context of ", || tr("Read the context of {name}")),
        ("Read ", || tr("Read {name}")),
    ];
    for (start, text) in named {
        if let Some(name) = summary.strip_prefix(start).filter(|name| !name.is_empty()) {
            return fill(text(), "name", name);
        }
    }
    if summary.starts_with("Caught up since") {
        return tr("Asked what is new");
    }
    summary.to_owned().into()
}

/// `Listed 3 meetings` or `Searched "x": 3 found`.
fn counted(summary: &str) -> Option<(&str, &str)> {
    let rest = summary
        .strip_prefix("Listed")
        .or_else(|| summary.strip_prefix("Searched"))?;
    let at = rest.find(|it: char| it.is_ascii_digit())?;
    let (before, rest) = rest.split_at(at);
    let (count, what) = rest.split_once(' ')?;
    let is_count = count.chars().all(|it| it.is_ascii_digit());
    (before.ends_with(' ') && is_count).then_some((count, what))
}

fn entries(form: &mut Form) -> (bool, Rc<Vec<AgentActivity>>) {
    let cx = &mut *form.cx;
    let live = form.view.kept.integrations.history.get_or_insert_with(|| {
        let live = Live::new(
            &["agent_activity"],
            |db| {
                Box::pin(async move {
                    let input = ListAgentActivityInput {
                        limit: Some(MOST),
                        ..ListAgentActivityInput::default()
                    };
                    Ok(list_activity(db.pool(), input).await?)
                })
            },
            cx,
        );
        cx.observe(&live, |_, _, cx| cx.notify()).detach();
        live
    });
    let live = live.read(cx);
    (live.loaded(), live.value())
}

/// What the agents read and changed, each change with its undo.
pub fn section(form: &mut Form) -> AnyElement {
    let (loaded, entries) = entries(form);
    let only = form.view.kept.integrations.only_changes;
    let choices = [
        ("history-all", tr("Everything"), false),
        ("history-changes", tr("Changes"), true),
    ]
    .map(|(id, label, changes)| {
        segment(id, label, only == changes, form.window)
            .debug_selector(|| id.into())
            .on_click(form.cx.listener(move |view, _, _, cx| {
                view.kept.integrations.only_changes = changes;
                cx.notify();
            }))
    });
    let choices = segments(tr("History"), form.window).children(choices);
    let rows: Vec<_> = entries
        .iter()
        .filter(|entry| !only || entry.kind == AgentActivityKind::Write)
        .map(|entry| row(form, entry))
        .collect();
    let body = if rows.is_empty() {
        div()
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme(form.window).text_muted)
            .when(loaded, |view| view.child(tr("Nothing yet.")))
            .into_any_element()
    } else {
        let column = |title, width| Column { title, width };
        let columns = vec![
            column(tr("Agent"), Some(130.)),
            column(tr("Activity"), None),
            column(tr("When"), Some(96.)),
            column(SharedString::default(), Some(80.)),
        ];
        table(columns, rows, form.window)
    };
    form.section_with(
        tr("History"),
        Some(tr("What agents read and changed.")),
        Some(choices.into_any_element()),
        vec![body],
    )
}

fn row(form: &mut Form, entry: &AgentActivity) -> Vec<AnyElement> {
    let colors = theme(form.window);
    let changed = (entry.kind == AgentActivityKind::Write).then(|| {
        let ink = if is_dark(form.window) {
            0xfbbf24
        } else {
            0xb45309
        };
        div()
            .flex_shrink_0()
            .px_2()
            .py(px(1.))
            .rounded(radius::MD)
            .bg(colors.surface_raised_base)
            .text_size(TEXT_XS)
            .font_weight(MEDIUM)
            .text_color(rgb(ink))
            .child(tr("Changed"))
    });
    let what = div().flex().items_center().gap_2().children(changed).child(
        div()
            .min_w_0()
            .line_clamp(2)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .child(describe(&entry.summary)),
    );
    let quiet = |text| {
        div()
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .child(text)
    };
    let way_back = if entry.undone_at.is_some() {
        quiet(tr("Undone")).into_any_element()
    } else if entry.can_undo {
        let undoing = form.view.kept.integrations.undoing;
        let id = entry.id.clone();
        let button = text_button(
            SharedString::from(format!("undo-{id}")),
            tr("Undo"),
            form.window,
        );
        off(button, undoing)
            .when(!undoing, |view| {
                view.on_click(form.cx.listener(move |view, _, _, cx| {
                    undo(id.clone(), view, cx);
                }))
            })
            .into_any_element()
    } else {
        div().into_any_element()
    };
    vec![
        div()
            .truncate()
            .font_weight(MEDIUM)
            .child(SharedString::from(entry.connection_name.clone()))
            .into_any_element(),
        what.into_any_element(),
        quiet(time_ago(Some(&entry.created_at))).into_any_element(),
        way_back,
    ]
}

fn undo(id: String, view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let annotations = annotate::folder(cx.global::<Store>());
    view.kept.integrations.undoing = true;
    super::store(
        cx,
        |db| async move {
            let undone = undo_activity(db.pool(), &annotations, &id).await;
            // A note may have gone back to its folder.
            store::folders::tell(&db);
            undone.map_err(|error| error.to_string())
        },
        |view, undone, cx| {
            view.kept.integrations.undoing = false;
            match undone {
                Ok(()) => view.said(tr("Undone"), cx),
                Err(error) => view.failed(error, cx),
            }
            if let Some(live) = &view.kept.integrations.history {
                live.update(cx, Live::reload);
            }
        },
    );
    cx.notify();
}
