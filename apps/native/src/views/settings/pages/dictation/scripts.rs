//! The person's own TypeScript over each dictation, in the order listed.

use std::collections::HashMap;

use anlg_script_transform::{
    ScriptContext,
    chain::{self, DictationScript, ScriptCheck},
};
use gpui::{AnyElement, App, Context, SharedString, div, prelude::*};
use serde_json::{Value, json};

use super::{
    Rows,
    lists::{Listed, edit},
};
use crate::{
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon_button, text_button},
        controls,
        theme::{radius, theme},
    },
    views::settings::{
        SettingsView,
        form::{FieldLook, Form, chosen, set},
    },
};

pub const MOST_SCRIPTS: usize = 20;

/// What a new one starts from.
const TEMPLATE: &str = "export default (
  text: string,
  context: { app: string | null; language: string | null },
) => {
  return text.replaceAll(\"->\", \"→\");
};
";

/// What was found out about the scripts, and what trying one gave.
#[derive(Default)]
pub struct Checked {
    /// By the source. None while it is looked at.
    sources: HashMap<String, Option<ScriptCheck>>,
    /// The one that is asked about using the network.
    asking: Option<String>,
    pub wrong: Option<SharedString>,
    tried: Option<(String, Vec<String>)>,
}

impl Checked {
    pub fn forget_draft(&mut self) {
        self.wrong = None;
        self.tried = None;
    }
}

fn store_list(list: Vec<Value>, cx: &mut App) {
    set(Listed::Script.key(), json!(list).to_string(), cx);
}

fn change(id: &str, how: impl FnOnce(&mut Value), cx: &mut App) {
    let mut list = chosen(cx).list(Listed::Script.key());
    if let Some(script) = list.iter_mut().find(|script| script["id"] == *id) {
        how(script);
        store_list(list, cx);
    }
}

pub fn scripts(form: &mut Form) -> Rows {
    let list: Vec<Value> = form
        .settings
        .list(Listed::Script.key())
        .into_iter()
        .filter(|script| script["id"].is_string())
        .collect();
    let mut rows = Vec::new();
    let add = text_button("add-script", tr("Add script"), form.window).on_click(form.cx.listener(
        |view, _, _, cx| {
            let new = json!({ "source": TEMPLATE });
            edit(view, Listed::Script, &new, cx);
        },
    ));
    let full = list.len() >= MOST_SCRIPTS;
    let add = div().when(!full, |view| view.child(add));
    rows.push(form.row(
        "dictation-scripts",
        Some(tr("Change each dictation's text with your own TypeScript, after cleanup and translation and before your signature. Scripts run in order, cut off from your files and from Librelog, and can't use the network unless you allow it. If one fails, the text stays as it was.")),
        add,
    ));
    let count = list.len();
    for (at, script) in list.iter().enumerate() {
        rows.push(row(form, at, count, script));
    }
    rows
}

fn row(form: &mut Form, at: usize, count: usize, script: &Value) -> AnyElement {
    let colors = theme(form.window);
    let name = Listed::Script.name(script);
    let id = script["id"].as_str().unwrap_or_default().to_owned();
    let mv = |form: &Form, name: SharedString, icon, by: isize| {
        icon_button(
            SharedString::from(format!("move-script-{at}-{by}")),
            name,
            icon,
            form.window,
        )
        .on_click(move |_, _, cx| {
            let mut list = chosen(cx).list(Listed::Script.key());
            let to = at.saturating_add_signed(by);
            if at < list.len() && to < list.len() {
                list.swap(at, to);
                store_list(list, cx);
            }
        })
    };
    let earlier = (at > 0).then(|| {
        let name = fill(tr("Run {name} earlier"), "name", &name);
        mv(form, name, "ArrowUp01Icon", -1)
    });
    let later = (at + 1 < count).then(|| {
        let name = fill(tr("Run {name} later"), "name", &name);
        mv(form, name, "ArrowDown01Icon", 1)
    });
    let changed = script.clone();
    let pencil = icon_button(
        SharedString::from(format!("edit-script-{at}")),
        fill(tr("Edit {name}"), "name", &name),
        "PencilEdit01Icon",
        form.window,
    )
    .on_click(
        form.cx
            .listener(move |view, _, _, cx| edit(view, Listed::Script, &changed, cx)),
    );
    let removed = id.clone();
    let remove = icon_button(
        SharedString::from(format!("remove-script-{at}")),
        fill(tr("Remove {name}"), "name", &name),
        "TrashIcon",
        form.window,
    )
    .on_click(move |_, _, cx| {
        let mut list = chosen(cx).list(Listed::Script.key());
        list.retain(|script| script["id"] != *removed);
        store_list(list, cx);
    });
    let on = script["enabled"].as_bool().unwrap_or_default();
    let turned = id.clone();
    let switch = controls::switch(
        SharedString::from(format!("run-script-{at}")),
        fill(tr("Run {name}"), "name", &name),
        on,
        true,
        form.window,
    )
    .on_click(move |_, _, cx| change(&turned, |script| script["enabled"] = (!on).into(), cx));
    let network = network(form, &id, &name, script);
    div()
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(radius::LG)
        .border_1()
        .border_color(colors.border_muted)
        .text_size(TEXT)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().min_w_0().flex_1().truncate().child(name))
                .children(earlier)
                .children(later)
                .child(pencil)
                .child(remove)
                .child(div().ml_2().child(switch)),
        )
        .children(network)
        .into_any_element()
}

/// What is known of a script. It is looked at the first time.
fn check(
    view: &mut SettingsView,
    source: &str,
    cx: &mut Context<SettingsView>,
) -> Option<ScriptCheck> {
    if let Some(known) = view.kept.scripts.sources.get(source) {
        return known.clone();
    }
    let source = source.to_owned();
    view.kept.scripts.sources.insert(source.clone(), None);
    let looked = source.clone();
    let work = cx
        .background_executor()
        .spawn(async move { chain::check(&looked) });
    cx.spawn(async move |this, cx| {
        let found = work.await;
        let _ = this.update(cx, |view, cx| {
            view.kept.scripts.sources.insert(source, Some(found));
            cx.notify();
        });
    })
    .detach();
    None
}

/// Asks before a script that mentions `fetch` may use the network.
fn network(form: &mut Form, id: &str, name: &str, script: &Value) -> Option<AnyElement> {
    let source = script["source"].as_str().unwrap_or_default();
    let found = check(form.view, source, form.cx)?;
    let colors = theme(form.window);
    if let Some(error) = found.error {
        return Some(
            div()
                .text_size(TEXT_XS)
                .text_color(colors.danger)
                .child(error)
                .into_any_element(),
        );
    }
    if !found.access.network {
        return None;
    }
    let allowed = script["approved"] == *found.access.hash;
    let (of, hash) = (id.to_owned(), found.access.hash.clone());
    if form.view.kept.scripts.asking.as_deref() == Some(id) && !allowed {
        let hosts = found.access.hosts.join(", ");
        let no = text_button("network-no", tr("Cancel"), form.window).on_click(form.cx.listener(
            |view, _, _, cx| {
                view.kept.scripts.asking = None;
                cx.notify();
            },
        ));
        let yes = text_button("network-yes", tr("Allow network"), form.window).on_click(
            form.cx.listener(move |view, _, _, cx| {
                view.kept.scripts.asking = None;
                let hash = hash.clone();
                change(&of, |script| script["approved"] = hash.into(), cx);
            }),
        );
        return Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .text_size(TEXT_XS)
                .child(fill(tr("Let {name} use the network?"), "name", name))
                .child(div().text_color(colors.text_muted).child(tr("It will be able to send the text of every dictation, the app you dictate into and its language to other computers. Allow it only if you wrote it or have read it. If the script changes, Librelog asks again.")))
                .when(!hosts.is_empty(), |view| {
                    view.child(fill(tr("It connects to: {hosts}"), "hosts", &hosts))
                })
                .when(found.access.partial, |view| {
                    view.child(div().text_color(colors.danger).child(tr("It puts some addresses together as it runs, so it may connect to others that can't be listed here.")))
                })
                .child(div().flex().justify_end().gap_2().child(no).child(yes))
                .into_any_element(),
        );
    }
    let text = if allowed {
        tr("Can use the network, so it can send your dictations out.")
    } else {
        tr("Wants to use the network. It can't until you allow it.")
    };
    let button = if allowed {
        text_button("block-network", tr("Block network"), form.window)
            .on_click(move |_, _, cx| change(&of, |script| script["approved"] = Value::Null, cx))
    } else {
        text_button("allow-network", tr("Allow network…"), form.window).on_click(form.cx.listener(
            move |view, _, _, cx| {
                view.kept.scripts.asking = Some(of.clone());
                cx.notify();
            },
        ))
    };
    Some(
        div()
            .id(SharedString::from(format!("network-{id}")))
            .flex()
            .items_center()
            .gap_2()
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .child(div().min_w_0().flex_1().child(text))
            .child(button)
            .into_any_element(),
    )
}

/// The part of the dialog where a script can be tried.
pub fn try_out(form: &mut Form) -> Rows {
    let label = tr("Try it");
    let look = FieldLook::new(label.clone(), tr("Text to run the script on")).rows(2);
    let sample = form.entry("draft-sample", "", look, attempt);
    let sample = form.labelled_field(label, None, sample);
    let run = text_button("try-script", tr("Run"), form.window)
        .on_click(form.cx.listener(|view, _, _, cx| attempt(view, cx)));
    let colors = theme(form.window);
    let kept = &form.view.kept.scripts;
    let mut rows = vec![sample, div().flex().child(run).into_any_element()];
    if let Some((text, logs)) = &kept.tried {
        rows.push(
            div()
                .id("script-tried")
                .a11y_status(text.clone(), false)
                .p_3()
                .rounded(radius::LG)
                .border_1()
                .border_color(colors.border)
                .text_size(TEXT)
                .child(text.clone())
                .into_any_element(),
        );
        if !logs.is_empty() {
            rows.push(form.note(logs.join("\n").into()));
        }
    }
    if let Some(wrong) = kept.wrong.clone() {
        rows.push(
            div()
                .id("script-wrong")
                .a11y_status(wrong.clone(), true)
                .text_color(colors.danger)
                .child(wrong)
                .into_any_element(),
        );
    }
    rows
}

fn attempt(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let sample = view.typed_in("draft-sample", cx);
    let source = view.typed_in("draft-source", cx);
    if sample.trim().is_empty() {
        return;
    }
    view.kept.scripts.forget_draft();
    let approved = view.kept.draft.as_ref().and_then(|draft| {
        let approved = draft.values.get("approved")?;
        Some(approved.as_str()?.to_owned())
    });
    let work = cx.background_executor().spawn(async move {
        let script = DictationScript {
            id: String::new(),
            source,
            approved,
        };
        chain::run(sample, &[script], &ScriptContext::default())
    });
    cx.spawn(async move |this, cx| {
        let done = work.await;
        let _ = this.update(cx, |view, cx| {
            let kept = &mut view.kept.scripts;
            match done.failures.into_iter().next() {
                Some(failure) => kept.wrong = Some(failure.message.into()),
                None => kept.tried = Some((done.text, done.logs)),
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

/// Looks at the source before it is saved, and saves it when it can run.
pub fn save_when_right(
    view: &mut SettingsView,
    keep: impl FnOnce(&mut SettingsView, &mut Context<SettingsView>) + 'static,
    cx: &mut Context<SettingsView>,
) {
    view.kept.scripts.forget_draft();
    let source = view.typed_in("draft-source", cx);
    let work = cx
        .background_executor()
        .spawn(async move { chain::check(&source).error });
    cx.spawn(async move |this, cx| {
        let wrong = work.await;
        let _ = this.update(cx, |view, cx| {
            match wrong {
                Some(wrong) => view.kept.scripts.wrong = Some(wrong.into()),
                None => keep(view, cx),
            }
            cx.notify();
        });
    })
    .detach();
}
