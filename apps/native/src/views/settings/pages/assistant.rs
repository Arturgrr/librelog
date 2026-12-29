use std::path::PathBuf;

use gpui::{AnyElement, App, Context, PathPromptOptions, SharedString, div, prelude::*, px};
use serde::Serialize;
use uuid::Uuid;

use super::super::{
    Content, Page, SettingsView,
    ai::Picks,
    form::{FieldLook, Form, chosen, set},
    keys::{Group, SHORTCUTS},
    open_settings,
};
use super::servers;
use crate::{
    assistant::{
        BadSkill, LONGEST_PROMPT, LONGEST_PROMPT_NAME, LONGEST_SKILL, MOST_SKILLS, SavedPrompt,
        Skill, prompt_name,
    },
    i18n::{fill, tr},
    providers::Writes,
    store::Store,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon_button, primary_button, raise, text_button},
        controls::switch,
        theme::{MEDIUM, radius, theme},
    },
};

const LONGEST_ROLE: usize = 120;
const LONGEST_ABOUT: usize = 1_000;
const NEW: &str = "new";
const NAME: &str = "prompt-name";
const TEXT_OF: &str = "prompt-text";

pub fn page(form: &mut Form) -> Content {
    let model = form.model("assistant-model", Picks::Text(Writes::Assistant));
    let meaning = by_meaning(form);
    let review = form.toggle(
        "chat-review-summary-edits",
        "chat_review_summary_edits",
        Some(tr("See what the chat would change in a summary and accept it. When off, changes are made at once and can be undone.")),
    );
    let body = vec![
        form.section(tr("Model"), None, vec![model, meaning]),
        form.section(tr("Changes to summaries"), None, vec![review]),
        if cfg!(windows) {
            div().into_any_element()
        } else {
            talking(form)
        },
        about_you(form),
        prompts(form),
        skills(form),
        servers::section(form),
    ];
    Content::new(tr("Assistant"), body)
}

fn talking(form: &mut Form) -> AnyElement {
    let keys = SHORTCUTS.iter().filter(|it| it.group == Group::Assistant);
    let rows = form.shortcuts(keys);
    form.section(
        tr("Voice chat"),
        Some(tr("Talk with the chat and hear its answers in this computer's own voice. Start it with the button beside the chat's microphone. Your transcription model turns what you say into text, and the audio isn't kept.")),
        vec![rows],
    )
}

fn by_meaning(form: &mut Form) -> AnyElement {
    let set_up = text_button("set-up-meaning", tr("Set up"), form.window)
        .on_click(|_, _, cx| open_settings(Page::OtherModels, None, cx));
    form.named_row(
        "search-by-meaning",
        tr("Search by meaning"),
        Some(tr(
            "Finds meetings by what they were about, with a model on this computer.",
        )),
        set_up,
    )
}

fn about_you(form: &mut Form) -> AnyElement {
    let role = form.settings.text("profile_role").to_string();
    let look = FieldLook::new(tr("Your role"), tr("For example: Product manager"));
    let role = form.text(
        "profile-role",
        &role,
        look.at_most(LONGEST_ROLE),
        |text, cx| {
            set("profile_role", text.trim(), cx);
            Ok(())
        },
    );
    let role = form.row("profile-role", None, role);
    let about = form.settings.text("profile_about_me").to_string();
    let look = FieldLook::new(
        tr("About me"),
        tr(
            "For example: I lead the mobile team at Acme. In summaries, focus on decisions and on what I need to do.",
        ),
    );
    let field = form.text(
        "about-me",
        &about,
        look.rows(3).at_most(LONGEST_ABOUT),
        |text, cx| {
            set("profile_about_me", text.trim(), cx);
            Ok(())
        },
    );
    let count = form.view.typed_in("about-me", form.cx).chars().count();
    let about = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(MEDIUM)
                .child(tr("About me")),
        )
        .child(field)
        .child(form.note(format!("{} / {LONGEST_ABOUT}", count.min(LONGEST_ABOUT)).into()));
    let about = form.found("about-me", about);
    form.section(
        tr("About you"),
        Some(tr("Every summary and chat answer takes this into account, so they're written from your point of view. It's sent to your AI model with them.")),
        vec![role, about],
    )
}

pub fn store_list(key: &'static str, list: &[impl Serialize], cx: &mut App) {
    match serde_json::to_string(list) {
        Ok(list) => set(key, list, cx),
        Err(error) => tracing::error!(%error, key, "could not write a list of the settings"),
    }
}

/// Changes the list as it is now, not as it was drawn.
fn change_prompts(change: impl FnOnce(&mut Vec<SavedPrompt>), cx: &mut App) {
    let mut list = SavedPrompt::all(&chosen(cx));
    change(&mut list);
    store_list("chat_saved_prompts", &list, cx);
}

fn change_skills(change: impl FnOnce(&mut Vec<Skill>), cx: &mut App) {
    let mut list = Skill::all(&chosen(cx));
    change(&mut list);
    store_list("chat_skills", &list, cx);
}

/// Why the prompt can't have this name, if it can't.
fn name_problem(list: &[SavedPrompt], editing: &str, typed: &str) -> Option<SharedString> {
    let name = prompt_name(typed);
    if name.is_empty() {
        return Some(tr("Give it a name."));
    }
    let taken = list
        .iter()
        .any(|other| other.id != editing && prompt_name(&other.name) == name);
    taken.then(|| fill(tr("Another prompt is named /{name}."), "name", &name))
}

fn edit_prompt(view: &mut SettingsView, id: Option<String>, cx: &mut Context<SettingsView>) {
    view.kept.prompt = id;
    view.fields.remove(NAME);
    view.fields.remove(TEXT_OF);
    cx.notify();
}

fn save_prompt(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(editing) = view.kept.prompt.clone() else {
        return;
    };
    let (name, text) = (view.typed_in(NAME, cx), view.typed_in(TEXT_OF, cx));
    let list = SavedPrompt::all(&chosen(cx));
    if text.is_empty() || name_problem(&list, &editing, &name).is_some() {
        return;
    }
    let is_new = editing == NEW;
    let saved = SavedPrompt {
        id: if is_new {
            Uuid::new_v4().to_string()
        } else {
            editing
        },
        name: prompt_name(&name),
        text: text.chars().take(LONGEST_PROMPT).collect(),
    };
    change_prompts(
        |list| match list.iter_mut().find(|prompt| prompt.id == saved.id) {
            Some(prompt) => *prompt = saved,
            None => list.push(saved),
        },
        cx,
    );
    edit_prompt(view, None, cx);
}

/// A name and what it is, with what can be done to it.
fn entry(
    form: &Form,
    name: SharedString,
    about: SharedString,
    actions: Vec<AnyElement>,
) -> AnyElement {
    let colors = theme(form.window);
    div()
        .flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(radius::MD)
        .border_1()
        .border_color(colors.border_base)
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(MEDIUM)
                        .child(name),
                )
                .when(!about.is_empty(), |view| {
                    view.child(
                        div()
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .text_color(colors.text_muted)
                            .line_clamp(2)
                            .child(about),
                    )
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1()
                .children(actions),
        )
        .into_any_element()
}

fn prompts(form: &mut Form) -> AnyElement {
    let list = SavedPrompt::all(&form.settings);
    let editing = form.view.kept.prompt.clone();
    let mut rows = Vec::new();
    for prompt in &list {
        if editing.as_ref() == Some(&prompt.id) {
            rows.push(prompt_form(form, &list, prompt));
            continue;
        }
        let (edited, removed) = (prompt.id.clone(), prompt.id.clone());
        let edit = icon_button(
            SharedString::from(format!("edit-prompt-{}", prompt.name)),
            fill(tr("Edit /{name}"), "name", &prompt.name),
            "PencilEdit01Icon",
            form.window,
        )
        .on_click(form.cx.listener(move |view, _, _, cx| {
            edit_prompt(view, Some(edited.clone()), cx);
        }));
        let remove = icon_button(
            SharedString::from(format!("remove-prompt-{}", prompt.name)),
            fill(tr("Delete /{name}"), "name", &prompt.name),
            "TrashIcon",
            form.window,
        )
        .on_click(move |_, _, cx| change_prompts(|list| list.retain(|it| it.id != removed), cx));
        rows.push(entry(
            form,
            format!("/{}", prompt.name).into(),
            prompt.text.clone().into(),
            vec![edit.into_any_element(), remove.into_any_element()],
        ));
    }
    if editing.as_deref() == Some(NEW) {
        let empty = SavedPrompt {
            id: NEW.into(),
            name: String::new(),
            text: String::new(),
        };
        rows.push(prompt_form(form, &list, &empty));
    } else {
        let add = text_button("new-prompt", tr("New prompt"), form.window).on_click(
            form.cx
                .listener(|view, _, _, cx| edit_prompt(view, Some(NEW.into()), cx)),
        );
        rows.push(div().flex().child(add).into_any_element());
    }
    let section = form.section(
        tr("Saved prompts"),
        Some(tr("Run one in the chat by typing / and its name, such as /tldr. They're kept on this computer.")),
        vec![list_of(rows)],
    );
    form.found("saved-prompts", div().child(section))
}

fn list_of(rows: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(rows)
        .into_any_element()
}

fn prompt_form(form: &mut Form, list: &[SavedPrompt], prompt: &SavedPrompt) -> AnyElement {
    let name = form.entry(
        NAME,
        &prompt.name,
        FieldLook::new(tr("Name"), tr("tldr")).at_most(LONGEST_PROMPT_NAME),
        save_prompt,
    );
    let text = form.entry(
        TEXT_OF,
        &prompt.text,
        FieldLook::new(
            tr("Prompt"),
            tr("For example: Give me a TL;DR of this meeting in three bullet points."),
        )
        .rows(3)
        .at_most(LONGEST_PROMPT),
        save_prompt,
    );
    let (typed_name, typed_text) = (
        form.view.typed_in(NAME, form.cx),
        form.view.typed_in(TEXT_OF, form.cx),
    );
    let name_wrong = name_problem(list, &prompt.id, &typed_name);
    let text_wrong = typed_text.is_empty().then(|| tr("Write the prompt."));
    let can_save = name_wrong.is_none() && text_wrong.is_none();
    let name_wrong = name_wrong.filter(|_| form.view.was_changed(NAME));
    let text_wrong = text_wrong.filter(|_| form.view.was_changed(TEXT_OF));
    let colors = theme(form.window);
    let name = div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(TEXT)
        .child("/")
        .child(name);
    let name = form.labelled_field(tr("Name"), None, name);
    let text = form.labelled_field(tr("Prompt"), None, text);
    let problem = |id: &'static str, why: Option<SharedString>| {
        why.map(|why| {
            div()
                .id(id)
                .a11y_status(why.clone(), true)
                .text_size(TEXT_XS)
                .text_color(colors.danger)
                .child(why)
        })
    };
    let buttons = div()
        .flex()
        .justify_end()
        .gap_2()
        .child(
            text_button("leave-prompt", tr("Cancel"), form.window).on_click(
                form.cx
                    .listener(|view, _, _, cx| edit_prompt(view, None, cx)),
            ),
        )
        .child(
            primary_button("save-prompt", tr("Save prompt"), form.window)
                .when(!can_save, |view| view.opacity(0.5))
                .on_click(form.cx.listener(|view, _, _, cx| save_prompt(view, cx))),
        );
    raise(div(), form.window)
        .bg(colors.card)
        .p_3()
        .rounded(radius::MD)
        .flex()
        .flex_col()
        .gap_3()
        .child(name)
        .children(problem("name-problem", name_wrong))
        .child(text)
        .children(problem("text-problem", text_wrong))
        .child(buttons)
        .into_any_element()
}

fn skills(form: &mut Form) -> AnyElement {
    let list = Skill::all(&form.settings);
    let mut rows = Vec::new();
    for skill in &list {
        let (turned, removed, on) = (skill.id.clone(), skill.id.clone(), skill.enabled);
        let turn = switch(
            SharedString::from(format!("use-skill-{}", skill.name)),
            fill(tr("Use {0} in the chat"), "0", &skill.name),
            on,
            true,
            form.window,
        )
        .on_click(move |_, _, cx| {
            change_skills(
                |list| {
                    if let Some(skill) = list.iter_mut().find(|it| it.id == turned) {
                        skill.enabled = !on;
                    }
                },
                cx,
            );
        });
        let remove = icon_button(
            SharedString::from(format!("remove-skill-{}", skill.name)),
            fill(tr("Remove {0}"), "0", &skill.name),
            "TrashIcon",
            form.window,
        )
        .on_click(move |_, _, cx| change_skills(|list| list.retain(|it| it.id != removed), cx));
        rows.push(entry(
            form,
            skill.name.clone().into(),
            skill.description.clone().into(),
            vec![turn.into_any_element(), remove.into_any_element()],
        ));
    }
    let add = text_button("add-skill", tr("Add SKILL.md"), form.window)
        .on_click(form.cx.listener(|_, _, _, cx| choose_skill(cx)));
    let colors = theme(form.window);
    let problem = form.view.kept.skill_problem.clone().map(|why| {
        div()
            .id("skill-problem")
            .a11y_status(why.clone(), true)
            .text_size(TEXT_XS)
            .text_color(colors.danger)
            .child(why)
    });
    rows.push(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(add)
            .children(problem)
            .into_any_element(),
    );
    let section = form.section(
        tr("Skills"),
        Some(tr("Teach the chat a workflow with a SKILL.md file. The chat sees each skill's name and description, and reads its instructions when a request needs them. They're sent to your AI model with the chat.")),
        vec![list_of(rows)],
    );
    form.found("chat-skills", div().child(section))
}

fn choose_skill(cx: &mut Context<SettingsView>) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |this, cx| {
        let Ok(Ok(Some(files))) = picked.await else {
            return;
        };
        let Some(file) = files.into_iter().next() else {
            return;
        };
        let _ = this.update(cx, |_, cx| add_skill(file, cx));
    })
    .detach();
}

pub fn add_skill(file: PathBuf, cx: &mut Context<SettingsView>) {
    let read = cx.global::<Store>().spawn(|_| async move {
        // Four bytes are the most that a character takes.
        let most = LONGEST_SKILL as u64 * 4;
        if tokio::fs::metadata(&file).await?.len() > most {
            return Ok(Err(BadSkill::TooLong));
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let text = String::from_utf8_lossy(&tokio::fs::read(&file).await?).into_owned();
        std::io::Result::Ok(Skill::read(Uuid::new_v4().to_string(), &text, &name))
    });
    cx.spawn(async move |this, cx| {
        let read = read.await;
        let _ = this.update(cx, |view, cx| {
            view.kept.skill_problem = match read {
                Ok(Ok(Ok(skill))) => keep_skill(skill, cx),
                Ok(Ok(Err(BadSkill::Empty))) => Some(tr("The file is empty.")),
                Ok(Ok(Err(BadSkill::TooLong))) => Some(fill(
                    tr("A skill holds at most {0} characters."),
                    "0",
                    "50,000",
                )),
                failed => {
                    tracing::error!(?failed, "could not read a skill");
                    Some(tr("Something went wrong"))
                }
            };
            cx.notify();
        });
    })
    .detach();
}

/// Adding a skill again under the same name updates it.
fn keep_skill(skill: Skill, cx: &mut App) -> Option<SharedString> {
    let list = Skill::all(&chosen(cx));
    if list.len() >= MOST_SKILLS {
        return Some(fill(
            tr("You can add up to {MAX_SKILLS} skills."),
            "MAX_SKILLS",
            &MOST_SKILLS.to_string(),
        ));
    }
    change_skills(
        |list| {
            let same = |it: &&mut Skill| it.name.to_lowercase() == skill.name.to_lowercase();
            match list.iter_mut().find(same) {
                Some(known) => {
                    known.name = skill.name;
                    known.description = skill.description;
                    known.content = skill.content;
                }
                None => list.push(skill),
            }
        },
        cx,
    );
    None
}
