use gpui::{
    AnyElement, App, Context, SharedString, anchored, deferred, div, point, prelude::*, px,
};
use serde_json::{Value, json};

use super::{
    Rows, open_apps,
    scripts::{save_when_right, try_out},
    styles,
};
use crate::{
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, icon_button, primary_button, text_button},
        input::TextInput,
        theme::{MEDIUM, radius, theme},
    },
    views::settings::{
        SettingsView,
        form::{FieldLook, Form, chosen, lines_of, set},
        pages::Draft,
    },
};

const MOST_IN_MODE: usize = 50;
pub const MOST_LISTED: usize = 20;
pub const LONGEST_PROMPT: usize = 4_000;

/// What a mode leaves as it is for every app.
const KEEP: &str = "keep";

/// The lists whose items have a dialog of their own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Listed {
    Prompt,
    Mode,
    Script,
}

impl Listed {
    pub fn key(self) -> &'static str {
        match self {
            Self::Prompt => "dictation_cleanup_prompts",
            Self::Mode => "dictation_modes",
            Self::Script => "dictation_scripts",
        }
    }

    pub fn name(self, item: &Value) -> SharedString {
        let name = item["name"].as_str().unwrap_or_default().trim();
        match self {
            _ if !name.is_empty() => name.to_owned().into(),
            Self::Prompt => tr("Untitled prompt"),
            Self::Mode => tr("Untitled mode"),
            Self::Script => tr("Untitled script"),
        }
    }

    fn about(self, item: &Value) -> SharedString {
        let of = |name: &str| texts(&item[name]);
        match self {
            Self::Prompt => match item["prompt"].as_str().unwrap_or_default().trim() {
                "" => tr("No prompt yet"),
                text => text.replace('\n', " ").into(),
            },
            Self::Mode => match [of("apps"), of("websites")].concat() {
                places if places.is_empty() => tr("No apps or websites yet"),
                places => places.join(", ").into(),
            },
            Self::Script => SharedString::default(),
        }
    }
}

fn texts(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|it| Some(it.as_str()?.to_owned()))
        .collect()
}

fn store_list(of: Listed, list: Vec<Value>, cx: &mut App) {
    set(of.key(), json!(list).to_string(), cx);
}

/// Gives a prompt its shortcut, or takes it away with an empty one.
pub fn set_prompt_shortcut(at: usize, shortcut: &str, cx: &mut App) {
    let mut list = chosen(cx).list(Listed::Prompt.key());
    let mut listed = list.iter_mut().filter(|item| item["id"].is_string());
    if let Some(prompt) = listed.nth(at) {
        prompt["shortcut"] = shortcut.into();
        store_list(Listed::Prompt, list, cx);
    }
}

/// Opens the dialog of an item, or of a new one.
pub fn edit(view: &mut SettingsView, of: Listed, item: &Value, cx: &mut Context<SettingsView>) {
    let id = item["id"]
        .as_str()
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
    let names = [
        "name",
        "prompt",
        "trigger",
        "apps",
        "websites",
        "instructions",
        "cleanup",
        "style",
        "voicePrompt",
        "promptId",
        "codeCommands",
        "presetId",
        "source",
        "enabled",
        "approved",
    ];
    view.kept.draft = Some(Draft {
        of,
        id,
        values: names
            .into_iter()
            .map(|name| (name, item[name].clone()))
            .collect(),
        focus: cx.focus_handle(),
        is_new: true,
    });
    cx.notify();
}

fn close(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    view.kept.draft = None;
    view.kept.scripts.forget_draft();
    view.fields.retain(|id, _| !id.starts_with("draft-"));
    cx.notify();
}

fn save(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let of = view.kept.draft.as_ref().map(|draft| draft.of);
    if of == Some(Listed::Script) {
        save_when_right(view, keep, cx);
    } else {
        keep(view, cx);
    }
}

fn keep(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(draft) = &view.kept.draft else {
        return;
    };
    let of = draft.of;
    let typed = |name: &str| view.typed_in(&format!("draft-{name}"), cx);
    let cut = |text: String| text.chars().take(LONGEST_PROMPT).collect::<String>();
    let mut list = chosen(cx).list(of.key());
    let old = list.iter_mut().find(|item| item["id"] == *draft.id);
    let mut item = match &old {
        Some(old) => (**old).clone(),
        None => json!({ "id": draft.id }),
    };
    item["name"] = typed("name").into();
    match of {
        Listed::Prompt => {
            item["prompt"] = cut(typed("prompt")).into();
            if item["shortcut"].is_null() {
                item["shortcut"] = "".into();
            }
        }
        Listed::Script => {
            item["source"] = typed("source").into();
            if old.is_none() {
                item["enabled"] = true.into();
                item["approved"] = Value::Null;
            }
        }
        Listed::Mode => {
            item["trigger"] = typed("trigger").into();
            item["instructions"] = cut(typed("instructions")).into();
            for name in ["apps", "websites"] {
                item[name] = json!(lines_of(&typed(name), MOST_IN_MODE));
            }
            for name in [
                "cleanup",
                "style",
                "voicePrompt",
                "promptId",
                "codeCommands",
                "presetId",
            ] {
                item[name] = draft.values[name].clone();
            }
        }
    }
    match old {
        Some(old) => *old = item,
        None => list.push(item),
    }
    store_list(of, list, cx);
    close(view, cx);
}

/// The items of a list, each with a way to change it and to take it out.
pub fn items(form: &mut Form, of: Listed) -> Option<AnyElement> {
    let list = form.settings.list(of.key());
    let list: Vec<_> = list.iter().filter(|item| item["id"].is_string()).collect();
    if list.is_empty() {
        return None;
    }
    let colors = theme(form.window);
    let mut view = div()
        .rounded(radius::LG)
        .border_1()
        .border_color(colors.border_muted);
    for (at, item) in list.into_iter().enumerate() {
        let (name, id) = (of.name(item), item["id"].clone());
        let changed = item.clone();
        let change = icon_button(
            SharedString::from(format!("edit-{of:?}-{at}")),
            fill(tr("Edit {0}"), "0", &name),
            "PencilEdit01Icon",
            form.window,
        )
        .on_click(
            form.cx
                .listener(move |view, _, _, cx| edit(view, of, &changed, cx)),
        );
        let remove = icon_button(
            SharedString::from(format!("remove-{of:?}-{at}")),
            fill(tr("Remove {name}"), "name", &name),
            "TrashIcon",
            form.window,
        )
        .on_click(move |_, _, cx| {
            let mut list = chosen(cx).list(of.key());
            list.retain(|item| item["id"] != id);
            store_list(of, list, cx);
        });
        let shortcut = (of == Listed::Prompt).then(|| {
            let keys = item["shortcut"].as_str().unwrap_or_default();
            form.prompt_shortcut(at, &name, keys)
        });
        let line = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT)
                            .font_weight(MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(colors.text_muted)
                            .child(of.about(item)),
                    ),
            )
            .child(change)
            .child(remove);
        view = view.child(
            div()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_3()
                .when(at > 0, |view| {
                    view.border_t_1().border_color(colors.border_muted)
                })
                .child(line)
                .children(shortcut),
        );
    }
    Some(view.into_any_element())
}

pub fn modes(form: &mut Form) -> Rows {
    let presets = super::presets::presets(form);
    let of = Listed::Mode;
    let mut rows = Vec::new();
    rows.extend(items(form, of));
    if form.settings.list(of.key()).len() < MOST_LISTED {
        let add = text_button("add-mode", tr("Add mode"), form.window).on_click(
            form.cx
                .listener(move |view, _, _, cx| edit(view, of, &Value::Null, cx)),
        );
        rows.push(div().flex().child(add).into_any_element());
    }
    let mut by_voice = vec![form.toggle(
        "spoken-mode-switch",
        "dictation_spoken_mode_switch",
        Some(tr("Start a dictation with a mode's spoken word, such as \"email, …\", to use that mode for it. Set each mode's word in Modes.")),
    )];
    by_voice.push(form.toggle(
        "voice-commands",
        "dictation_voice_commands",
        Some(tr("Start a dictation with the command word to control the computer instead of typing: \"command, open Firefox\" (asks first), \"command, scroll down\", \"scroll up\" or \"go back\". In Portuguese, \"comando, abrir …\", \"rolar para baixo\", \"rolar para cima\" or \"voltar\".")),
    ));
    if form.settings.is_on("dictation_voice_commands") {
        let word = form.settings.text("dictation_voice_command_word");
        let label = tr("Command word");
        let look = FieldLook::new(label.clone(), tr("command"));
        let field = form.text("voice-command-word", &word, look, |text, cx| {
            set("dictation_voice_command_word", text.trim(), cx);
            Ok(())
        });
        let hint = tr(
            "Leave it empty to use \"command\" and \"comando\". Pick a word you won't start ordinary dictations with.",
        );
        let field = form.labelled_field(label, Some(hint), field);
        by_voice.push(form.under(field));
    }
    vec![
        form.section(
            tr("Modes for apps and websites"),
            Some(tr("A mode changes how dictation is processed in the apps and websites it lists: its own cleanup instructions, style and speech model. A website it lists wins over an app, and anywhere else your settings above apply. To tell the website, Librelog reads the address of the page in front, on this computer only, and only in a browser whose private windows it can tell apart: Firefox, and Chrome, Chromium and Edge on Windows and Linux. In other browsers, a mode for the browser app applies.")),
            rows,
        ),
        form.rows(by_voice),
        presets,
    ]
}

/// The dialog of the mode or the prompt that is being changed.
pub fn dialog(form: &mut Form) -> Option<AnyElement> {
    let draft = form.view.kept.draft.as_mut()?;
    let (of, focus) = (draft.of, draft.focus.clone());
    if std::mem::take(&mut draft.is_new) {
        focus.focus(form.window, form.cx);
    }
    let (title, about) = match of {
        Listed::Prompt => (
            tr("Cleanup prompt"),
            tr(
                "Say what to do with each dictation, such as \"Write this as an email\". Your Dictionary and Writing style still apply.",
            ),
        ),
        Listed::Mode => (
            tr("Dictation mode"),
            tr("Anything left as in your settings keeps what you chose for dictation."),
        ),
        Listed::Script => (
            tr("Dictation script"),
            tr(
                "Export a function that takes the dictated text and returns what to type. It may be async, and has two seconds, or ten once you let it use the network with fetch.",
            ),
        ),
    };
    let content = match of {
        Listed::Prompt => prompt_fields(form),
        Listed::Mode => mode_fields(form),
        Listed::Script => script_fields(form),
    };
    let colors = theme(form.window);
    let cancel = text_button("cancel-draft", tr("Cancel"), form.window)
        .on_click(form.cx.listener(|view, _, _, cx| close(view, cx)));
    let keep = primary_button("save-draft", tr("Save"), form.window)
        .on_click(form.cx.listener(|view, _, _, cx| save(view, cx)));
    let size = form.window.viewport_size();
    let card = floating(form.window)
        .id("draft")
        .a11y_dialog(title.clone())
        .occlude()
        .w(px(520.))
        .max_h(size.height * 0.85)
        .overflow_y_scroll()
        .p_5()
        .flex()
        .flex_col()
        .gap_4()
        .text_size(TEXT_XS)
        .child(
            div()
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .font_weight(MEDIUM)
                        .child(title),
                )
                .child(div().text_color(colors.text_muted).child(about)),
        )
        .children(content)
        .child(div().flex().justify_end().gap_2().child(cancel).child(keep));
    let scrim = div()
        .id("draft-scrim")
        .track_focus(&focus)
        .w(size.width)
        .h(size.height)
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.scrim)
        .on_key_down(form.cx.listener(|view, event: &gpui::KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                close(view, cx);
            }
        }))
        .child(card);
    Some(
        div()
            .absolute()
            .child(deferred(
                anchored().position(point(px(0.), px(0.))).child(scrim),
            ))
            .into_any_element(),
    )
}

fn drafted(form: &Form, name: &str) -> Value {
    form.view
        .kept
        .draft
        .as_ref()
        .and_then(|draft| draft.values.get(name).cloned())
        .unwrap_or_default()
}

fn draft_text(
    form: &mut Form,
    name: &'static str,
    look: FieldLook,
    hint: Option<SharedString>,
) -> AnyElement {
    let value = match drafted(form, name) {
        Value::String(text) => text,
        list => texts(&list).join("\n"),
    };
    let label = look.label.clone();
    let id = SharedString::from(format!("draft-{name}"));
    let field = form.entry(id, &value, look, save);
    form.labelled_field(label, hint, field)
}

fn prompt_fields(form: &mut Form) -> Rows {
    vec![
        draft_text(form, "name", FieldLook::new(tr("Name"), tr("Email")), None),
        draft_text(
            form,
            "prompt",
            FieldLook::new(tr("Prompt"), tr("What your AI model does with each dictation")).rows(8),
            None,
        ),
        form.note(tr(
            "Write {{vocabulary}} where your Dictionary's terms should go. Without it, they are listed after your prompt.",
        )),
    ]
}

fn script_fields(form: &mut Form) -> Rows {
    let mut rows = vec![
        draft_text(form, "name", FieldLook::new(tr("Name"), tr("Arrows")), None),
        draft_text(
            form,
            "source",
            FieldLook::new(tr("TypeScript"), "").rows(12),
            None,
        ),
    ];
    rows.extend(try_out(form));
    rows
}

/// A choice of the draft: a word, a yes or a no, or nothing.
fn draft_choice(
    form: &mut Form,
    name: &'static str,
    label: SharedString,
    options: Vec<(String, SharedString)>,
) -> AnyElement {
    let value = match drafted(form, name) {
        Value::Bool(true) => "on".to_owned(),
        Value::Bool(false) => "off".to_owned(),
        Value::String(text) if !text.is_empty() => text,
        _ => KEEP.to_owned(),
    };
    let is_switch = matches!(name, "cleanup" | "voicePrompt" | "codeCommands");
    let view = form.cx.weak_entity();
    let control = form.select(
        SharedString::from(format!("draft-{name}")),
        label.clone(),
        &value,
        options,
        move |value, cx| {
            let value = match value {
                KEEP => Value::Null,
                value if is_switch => (value == "on").into(),
                value => value.into(),
            };
            let _ = view.update(cx, |view, cx| {
                if let Some(draft) = &mut view.kept.draft {
                    draft.values.insert(name, value);
                    cx.notify();
                }
            });
        },
    );
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .text_size(TEXT)
        .child(label)
        .child(div().w(px(224.)).child(control))
        .into_any_element()
}

fn mode_fields(form: &mut Form) -> Rows {
    let kept = || (KEEP.to_owned(), tr("As in your settings"));
    let choices = || vec![kept(), ("on".into(), tr("On")), ("off".into(), tr("Off"))];
    let mut rows = vec![
        draft_text(form, "name", FieldLook::new(tr("Name"), tr("Chat")), None),
        draft_text(
            form,
            "trigger",
            FieldLook::new(tr("Spoken word"), tr("email")),
            Some(tr(
                "With \"Choose a mode by voice\" on, starting a dictation with this word uses this mode for it, in any app.",
            )),
        ),
        draft_text(
            form,
            "apps",
            FieldLook::new(tr("Apps"), tr("One app name or bundle ID per line")).rows(3),
            None,
        ),
    ];
    let view = form.cx.weak_entity();
    rows.extend(open_apps(form, "mode", move |app, cx| {
        let _ = view.update(cx, |view, cx| {
            let Some(field) = view.fields.get("draft-apps") else {
                return;
            };
            let mut apps = lines_of(&field.input.read(cx).buffer.text, MOST_IN_MODE);
            if !apps.iter().any(|other| other.eq_ignore_ascii_case(app)) {
                apps.push(app.to_owned());
            }
            field.input.update(cx, |input: &mut TextInput, cx| {
                input.set_text(apps.join("\n"), cx);
            });
            cx.notify();
        });
    }));
    rows.push(draft_text(
        form,
        "websites",
        FieldLook::new(
            tr("Websites"),
            tr("One domain per line, like mail.google.com"),
        )
        .rows(3),
        None,
    ));
    rows.push(draft_choice(
        form,
        "cleanup",
        tr("Clean up with AI"),
        choices(),
    ));
    rows.push(draft_text(
        form,
        "instructions",
        FieldLook::new(
            tr("Cleanup instructions"),
            tr("Empty keeps your own instructions"),
        )
        .rows(3),
        None,
    ));
    let mut options = vec![kept()];
    options.extend(styles().map(|(style, name)| (style.to_owned(), name)));
    rows.push(draft_choice(form, "style", tr("Writing style"), options));
    rows.push(draft_choice(
        form,
        "voicePrompt",
        tr("Rewrite by voice"),
        choices(),
    ));
    let mut options = vec![kept(), ("none".into(), tr("None"))];
    options.extend(
        form.settings
            .list(Listed::Prompt.key())
            .iter()
            .filter_map(|item| Some((item["id"].as_str()?.to_owned(), Listed::Prompt.name(item)))),
    );
    rows.push(draft_choice(
        form,
        "promptId",
        tr("Cleanup prompt"),
        options,
    ));
    rows.push(draft_choice(
        form,
        "codeCommands",
        tr("Slash commands and file mentions"),
        choices(),
    ));
    let presets: Vec<_> = form
        .settings
        .list("dictation_presets")
        .iter()
        .filter_map(preset)
        .collect();
    if !presets.is_empty() {
        let mut options = vec![(KEEP.to_owned(), tr("The ones in use"))];
        options.extend(presets);
        rows.push(draft_choice(
            form,
            "presetId",
            tr("Language and speech model"),
            options,
        ));
    }
    rows
}

/// A language and a model kept together, as "Português · Model".
fn preset(preset: &Value) -> Option<(String, SharedString)> {
    let language = crate::i18n::own_language_name(preset["language"].as_str()?);
    let model = preset["modelLabel"]
        .as_str()
        .filter(|label| !label.is_empty())
        .or_else(|| preset["model"].as_str())?;
    Some((
        preset["id"].as_str()?.to_owned(),
        format!("{language} · {model}").into(),
    ))
}
