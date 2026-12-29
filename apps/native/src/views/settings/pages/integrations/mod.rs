//! "Agents and integrations": what other programs read from the app, and hear from it.

mod access;
mod agents;
mod api;
mod cli;
mod coding;
mod history;
mod hooks;
#[cfg(test)]
mod tests;
mod webhooks;

use std::{collections::HashMap, time::Duration};

use anlg_agent_access::{AgentActivity, AgentConnection};
use anlg_agent_setup::{cli::EmbeddedCliStatus, skills::SkillAgentStatus};
use anlg_local_api::{CreatedWebhook, WebhookInfo};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, SharedString, Stateful, Task, Window,
    div, prelude::*, px,
};

pub use self::history::describe;
use super::super::{
    Content, SettingsView,
    form::{FieldLook, Form},
};
use crate::{
    agents::{Agents, Outside, Server, agents as installed},
    i18n::{fill, tr},
    library::Live,
    store::Store,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, icon, icon_button, mono, raise},
        theme::{MEDIUM, radius, theme},
    },
};

const DOCS: &str = "https://github.com/Arturgrr/librelog/blob/main/docs/";
/// How often a server, and what other programs wrote, is looked at.
const LOOK: Duration = Duration::from_secs(5);

type Token = Option<Result<String, SharedString>>;

#[derive(Default)]
pub struct Kept {
    /// Looks at the servers and at the history while the page is open.
    looking: Option<Task<()>>,
    connections: Option<Entity<Live<Vec<AgentConnection>>>>,
    history: Option<Entity<Live<Vec<AgentActivity>>>>,
    only_changes: bool,
    undoing: bool,
    cli: Option<EmbeddedCliStatus>,
    installing: bool,
    skills: Vec<SkillAgentStatus>,
    teaching: bool,
    saving_bundle: bool,
    tokens: HashMap<&'static str, Token>,
    webhooks: Option<Entity<Live<Vec<WebhookInfo>>>>,
    /// The one that was just added, with the secret that shows once.
    created: Option<CreatedWebhook>,
    testing: bool,
}

pub fn page(form: &mut Form) -> Content {
    if let Some(agents) = installed(form.cx) {
        follow(form, &agents);
    }
    let parts = vec![
        ("agents", tr("Agents")),
        ("history", tr("History")),
        ("developers", tr("Developers")),
        ("webhooks", tr("Webhooks and hooks")),
    ];
    let body = match form.view.part.unwrap_or("agents") {
        "history" => vec![history::section(form)],
        "developers" => api::section(form).into_iter().collect(),
        "webhooks" => vec![webhooks::section(form), hooks::section(form)],
        _ => {
            let guide = guide("agents-guide", "agents/overview.mdx", form.window);
            [Some(div().flex().child(guide).into_any_element())]
                .into_iter()
                .chain([
                    cli::section(form),
                    Some(agents::section(form)),
                    agents::http(form),
                    Some(coding::section(form)),
                ])
                .flatten()
                .collect()
        }
    };
    Content {
        parts,
        ..Content::new(tr("Agents and integrations"), body)
    }
    .lead(tr(
        "What other programs read from Librelog, and hear from it.",
    ))
}

fn follow(form: &mut Form, agents: &Entity<Agents>) {
    if form.view.kept.integrations.looking.is_some() {
        return;
    }
    let seen = agents.clone();
    form.cx.observe(agents, |_, _, cx| cx.notify()).detach();
    let outside = agents.read(form.cx).outside();
    ask(
        form.cx,
        move || Ok((outside.cli(), outside.skills()?)),
        |view, found, _| match found {
            Ok((cli, skills)) => {
                view.kept.integrations.cli = Some(cli);
                view.kept.integrations.skills = skills;
            }
            Err(error) => tracing::error!(%error, "the agents were not looked for"),
        },
    );
    form.view.kept.integrations.looking = Some(form.cx.spawn(async move |view, cx| {
        loop {
            let there = view.update(cx, |view, cx| {
                seen.read(cx).look();
                let kept = &view.kept.integrations;
                if let Some(live) = &kept.connections {
                    live.update(cx, Live::reload);
                }
                if let Some(live) = &kept.history {
                    live.update(cx, Live::reload);
                }
            });
            if there.is_err() {
                return;
            }
            cx.background_executor().timer(LOOK).await;
        }
    }));
}

/// Does something that takes a while with the computer, then tells the page.
fn ask<T: Send + 'static>(
    cx: &mut Context<SettingsView>,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    then: impl FnOnce(&mut SettingsView, Result<T, String>, &mut Context<SettingsView>) + 'static,
) {
    let work = cx.background_spawn(async move { work() });
    tell(cx, work, then);
}

fn tell<T: 'static>(
    cx: &mut Context<SettingsView>,
    work: Task<Result<T, String>>,
    then: impl FnOnce(&mut SettingsView, Result<T, String>, &mut Context<SettingsView>) + 'static,
) {
    cx.spawn(async move |view, cx| {
        let done = work.await;
        let _ = view.update(cx, |view, cx| {
            then(view, done, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Changes something in the database, then tells the page.
fn store<T: Send + 'static, F>(
    cx: &mut Context<SettingsView>,
    work: impl FnOnce(std::sync::Arc<anlg_db_core::Db>) -> F,
    then: impl FnOnce(&mut SettingsView, Result<T, String>, &mut Context<SettingsView>) + 'static,
) where
    F: Future<Output = Result<T, String>> + Send + 'static,
{
    let work = cx.global::<Store>().spawn(work);
    let work = cx.background_spawn(async move { work.await.map_err(|error| error.to_string())? });
    tell(cx, work, then);
}

impl SettingsView {
    fn said(&mut self, text: SharedString, cx: &mut Context<Self>) {
        self.overlays
            .update(cx, |overlays, cx| overlays.say(text, None, cx));
    }

    fn failed(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = text.into();
        self.overlays
            .update(cx, |overlays, cx| overlays.say_failed(text, cx));
    }

    fn copied(&mut self, text: String, said: SharedString, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.said(said, cx);
    }
}

fn outside(cx: &App) -> Option<std::sync::Arc<dyn Outside>> {
    Some(installed(cx)?.read(cx).outside())
}

fn guide(id: &'static str, page: &'static str, window: &Window) -> Stateful<Div> {
    button(id, tr("Guide"), "ExternalLinkIcon", window)
        .debug_selector(|| id.into())
        .on_click(move |_, _, cx| cx.open_url(&format!("{DOCS}{page}")))
}

fn wrong(text: impl Into<SharedString>, window: &Window) -> AnyElement {
    let text = text.into();
    div()
        .id(text.clone())
        .a11y_status(text.clone(), true)
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(theme(window).danger)
        .child(text)
        .into_any_element()
}

/// Something to take to another program, in one line.
fn copy_field(form: &mut Form, id: &'static str, value: &str, said: SharedString) -> AnyElement {
    let colors = theme(form.window);
    let text = value.to_owned();
    let copy = icon_button(id, tr("Copy"), "CopyIcon", form.window)
        .size_6()
        .on_click(
            form.cx
                .listener(move |view, _, _, cx| view.copied(text.clone(), said.clone(), cx)),
        );
    div()
        .min_w_0()
        .px_2()
        .py_1()
        .flex()
        .items_center()
        .gap_2()
        .rounded(radius::MD)
        .border_1()
        .border_color(colors.border_base)
        .bg(colors.surface_raised_base)
        .child(
            mono(value.to_owned())
                .min_w_0()
                .flex_1()
                .truncate()
                .line_height(px(16.)),
        )
        .child(copy)
        .into_any_element()
}

/// A number to type, with what is wrong with it.
struct Number {
    id: &'static str,
    label: SharedString,
    value: f64,
    least: u32,
    most: u32,
    wrong: SharedString,
}

fn number_in(view: &SettingsView, number: &Number, cx: &App) -> Option<u32> {
    let text = view.typed_in(number.id, cx);
    let text = if view.fields.contains_key(number.id) {
        text
    } else {
        number.value.to_string()
    };
    text.parse()
        .ok()
        .filter(|it| (number.least..=number.most).contains(it))
}

fn number_field(
    form: &mut Form,
    number: Number,
    submit: fn(&mut SettingsView, &mut Context<SettingsView>),
) -> AnyElement {
    let look = FieldLook::new(number.label.clone(), "");
    let field = form.entry(number.id, &number.value.to_string(), look, submit);
    let problem = number_in(form.view, &number, form.cx)
        .is_none()
        .then(|| wrong(number.wrong.clone(), form.window));
    labelled(number.label, None, form.window)
        .child(field.w(px(128.)))
        .children(problem)
        .into_any_element()
}

/// A name over what it is for, in the size of the forms of this page.
fn labelled(label: SharedString, hint: Option<SharedString>, window: &Window) -> Div {
    let hint = hint.map(|hint| {
        div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .text_color(theme(window).text_muted)
            .child(hint)
    });
    div()
        .flex()
        .flex_col()
        .gap_1()
        .text_size(px(14.))
        .line_height(px(20.))
        .child(div().font_weight(MEDIUM).child(label))
        .children(hint)
}

struct Column {
    title: SharedString,
    /// None takes what the others leave.
    width: Option<f32>,
}

/// Rows of cells under their titles.
fn table(columns: Vec<Column>, rows: Vec<Vec<AnyElement>>, window: &Window) -> AnyElement {
    let colors = theme(window);
    let sized = |view: Div, width: Option<f32>| match width {
        Some(width) => view.w(px(width)).flex_shrink_0(),
        None => view.flex_1().min_w_0(),
    };
    let widths: Vec<_> = columns.iter().map(|column| column.width).collect();
    let line = || div().px_3().py_2().flex().items_center().gap_4();
    let head = line()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .font_weight(MEDIUM)
        .text_color(colors.text_muted)
        .children(
            columns
                .into_iter()
                .map(|column| sized(div(), column.width).child(column.title)),
        );
    let rows = rows.into_iter().map(|cells| {
        line()
            .border_t_1()
            .border_color(colors.border_muted)
            .children(
                cells
                    .into_iter()
                    .zip(&widths)
                    .map(|(cell, width)| sized(div(), *width).child(cell)),
            )
    });
    div()
        .rounded(radius::MD)
        .border_1()
        .border_color(colors.border_muted)
        .text_size(TEXT)
        .child(head)
        .children(rows)
        .into_any_element()
}

fn time_ago(at: Option<&str>) -> SharedString {
    let Some(at) = at.and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok()) else {
        return tr("Never");
    };
    let seconds = (chrono::Utc::now() - at.to_utc()).num_seconds().max(0) as f64;
    let minutes = (seconds / 60.).round();
    let hours = (minutes / 60.).round();
    let some = |text, name, count: f64| fill(tr(text), name, &count.to_string());
    if seconds < 60. {
        tr("Just now")
    } else if minutes < 60. {
        some("{minutes} min ago", "minutes", minutes)
    } else if hours < 24. {
        some("{hours} h ago", "hours", hours)
    } else {
        some("{days} days ago", "days", (hours / 24.).round())
    }
}

/// The token of a server, asked for once while the page is open.
fn token(form: &mut Form, server: Server, id: &'static str) -> Token {
    if let Some(token) = form.view.kept.integrations.tokens.get(id) {
        return token.clone();
    }
    form.view.kept.integrations.tokens.insert(id, None);
    let agents = installed(form.cx)?;
    let asked = agents.read(form.cx).token(server, form.cx);
    tell(form.cx, asked, move |view, token, _| {
        let token = Some(token.map_err(Into::into));
        view.kept.integrations.tokens.insert(id, token);
    });
    None
}

fn renew(server: Server, id: &'static str, said: SharedString, cx: &mut Context<SettingsView>) {
    let Some(agents) = installed(cx) else {
        return;
    };
    let made = agents.read(cx).new_token(server, cx);
    tell(cx, made, move |view, token, cx| match token {
        Ok(token) => {
            view.kept.integrations.tokens.insert(id, Some(Ok(token)));
            view.said(said, cx);
        }
        Err(error) => view.failed(error, cx),
    });
}

/// A name and what it is under it, with buttons beside them.
fn tool(
    title: impl IntoElement,
    about: Option<AnyElement>,
    buttons: Vec<AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(MEDIUM)
                        .child(title),
                )
                .children(about),
        )
        .child(div().flex().flex_shrink_0().gap_2().children(buttons))
        .into_any_element()
}

fn off(view: Stateful<Div>, off: bool) -> Stateful<Div> {
    view.when(off, |view| view.opacity(0.5).cursor_default())
}

fn boxed(window: &Window) -> Div {
    let colors = theme(window);
    raise(div(), window)
        .bg(colors.surface_raised_base)
        .p_3()
        .rounded(radius::MD)
}

fn sign(name: &'static str, window: &Window) -> impl IntoElement {
    icon(name, px(14.), theme(window).text_base).flex_shrink_0()
}
