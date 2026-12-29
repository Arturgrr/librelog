use std::rc::Rc;

use anlg_agent_access::{
    AgentConnection, AgentScope, UpdateAgentConnection, delete_connection, list_connections,
    update_connection,
};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use serde_json::json;

use super::{
    Column, access::AccessDialog, copy_field, installed, labelled, off, renew, store, table,
    time_ago, token, wrong,
};
use crate::{
    agents::{MCP_PORT_SETTING, Server, port},
    i18n::{fill, tr},
    library::Live,
    ui::{
        components::{TEXT_XS, button, danger_button, icon, primary_button, text_button},
        controls::switch,
        theme::{MEDIUM, theme},
    },
    views::settings::{
        SettingsView,
        form::{FieldLook, Form, set},
    },
};

const PORT: &str = "mcp-port";
const TOKEN: &str = "mcp-token";

/// What an agent may do, in one line.
pub fn summary(scope: Option<&AgentScope>) -> SharedString {
    let Some(scope) = scope else {
        return tr("Reads nothing until you choose its access");
    };
    let meetings = &scope.meetings;
    if meetings.only_meeting.is_some() {
        return tr("Only this meeting. May propose its first summary");
    }
    let mut parts = Vec::new();
    if meetings.all_meetings {
        parts.push(tr("All meetings"));
    } else {
        let tags = meetings.tags.iter().map(|tag| format!("#{tag}"));
        let names: Vec<_> = meetings.folders.iter().cloned().chain(tags).collect();
        if !names.is_empty() {
            parts.push(fill(tr("Folders: {0}"), "0", &names.join(", ")));
        }
    }
    if scope.annotations {
        parts.push(tr("Annotations"));
    }
    if scope.write_notes {
        parts.push(tr("Writes notes"));
    }
    if scope.control_recording {
        parts.push(tr("Controls the recording"));
    }
    parts.join(" · ").into()
}

fn connections(form: &mut Form) -> (bool, Rc<Vec<AgentConnection>>) {
    let cx = &mut *form.cx;
    let live = form
        .view
        .kept
        .integrations
        .connections
        .get_or_insert_with(|| {
            let live = Live::new(
                &["agent_connections"],
                |db| Box::pin(async move { Ok(list_connections(db.pool()).await?) }),
                cx,
            );
            cx.observe(&live, |_, _, cx| cx.notify()).detach();
            live
        });
    let live = live.read(cx);
    (live.loaded(), live.value())
}

/// Changes one, and shows what is wrong when it can't be.
pub fn change(id: String, change: UpdateAgentConnection, cx: &mut Context<SettingsView>) {
    store(
        cx,
        |db| async move {
            let changed = update_connection(db.pool(), &id, change).await;
            changed.map(|_| ()).map_err(|error| error.to_string())
        },
        after,
    );
}

fn after(view: &mut SettingsView, done: Result<(), String>, cx: &mut Context<SettingsView>) {
    if let Err(error) = done {
        view.failed(error, cx);
    }
    if let Some(live) = &view.kept.integrations.connections {
        live.update(cx, Live::reload);
    }
}

pub fn section(form: &mut Form) -> AnyElement {
    let (loaded, connections) = connections(form);
    let body = if connections.is_empty() {
        let empty = tr(
            "No agent yet. Copy the MCP config above into one, and it appears here the first time it connects.",
        );
        div()
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme(form.window).text_muted)
            .when(loaded, |view| view.child(empty))
            .into_any_element()
    } else {
        let column = |title, width| Column { title, width };
        let columns = vec![
            column(tr("Agent"), None),
            column(tr("Last used"), Some(96.)),
            column(tr("On"), Some(40.)),
            column(SharedString::default(), Some(210.)),
        ];
        let rows = connections.iter().map(|it| row(form, it)).collect();
        table(columns, rows, form.window)
    };
    let section = form.section(
        tr("Agents"),
        Some(tr("Agents on this computer that use the MCP server. Each one reads nothing until you choose what it can access. Those set up before this version keep reading, but not writing.")),
        vec![body],
    );
    form.found("agents", div().child(section))
}

fn row(form: &mut Form, agent: &AgentConnection) -> Vec<AnyElement> {
    let colors = theme(form.window);
    let name = if agent.id == "earlier-agents" {
        tr("Agents set up before 0.22")
    } else {
        agent.name.clone().into()
    };
    let who = div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            icon("CpuIcon", px(16.), colors.icon_base)
                .mt(px(2.))
                .flex_shrink_0(),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().font_weight(MEDIUM).child(name))
                .child(
                    div()
                        .text_size(TEXT_XS)
                        .line_height(px(16.))
                        .text_color(colors.text_muted)
                        .child(summary(agent.scope.as_ref())),
                ),
        );
    let used = div()
        .text_size(TEXT_XS)
        .child(time_ago(agent.last_used_at.as_deref()));
    let (id, on) = (agent.id.clone(), agent.enabled);
    let allow = switch(
        SharedString::from(format!("allow-{id}")),
        fill(tr("Allow {0}"), "0", &agent.name),
        on,
        true,
        form.window,
    )
    .on_click(form.cx.listener(move |_, _, _, cx| {
        let enabled = UpdateAgentConnection {
            enabled: Some(!on),
            ..UpdateAgentConnection::default()
        };
        change(id.clone(), enabled, cx);
    }));
    let only_one = agent
        .scope
        .as_ref()
        .is_some_and(|scope| scope.meetings.only_meeting.is_some());
    let access = (!only_one).then(|| {
        let id = SharedString::from(format!("access-{}", agent.id));
        let button = if agent.scope.is_some() {
            text_button(id, tr("Access"), form.window)
        } else {
            primary_button(id, tr("Choose access"), form.window)
        };
        let agent = agent.clone();
        button.on_click(form.cx.listener(move |view, _, window, cx| {
            let settings = cx.entity();
            let dialog = cx.new(|cx| AccessDialog::new(&agent, settings, cx));
            view.overlays
                .update(cx, |it, cx| it.open_dialog(dialog, window, cx));
        }))
    });
    let id = agent.id.clone();
    let remove = danger_button(
        SharedString::from(format!("remove-agent-{id}")),
        tr("Remove"),
        form.window,
    )
    .on_click(form.cx.listener(move |_, _, _, cx| {
        let id = id.clone();
        store(
            cx,
            |db| async move {
                let gone = delete_connection(db.pool(), &id).await;
                gone.map_err(|error| error.to_string())
            },
            after,
        );
    }));
    let buttons = div()
        .flex()
        .justify_end()
        .gap_1()
        .children(access)
        .child(remove);
    vec![
        who.into_any_element(),
        used.into_any_element(),
        allow.into_any_element(),
        buttons.into_any_element(),
    ]
}

pub fn http_config(url: &str, token: &str) -> String {
    let headers = json!({ "Authorization": format!("Bearer {token}") });
    let server = json!({ "type": "http", "url": url, "headers": headers });
    serde_json::to_string_pretty(&json!({ "mcpServers": { "librelog": server } }))
        .unwrap_or_default()
}

pub fn http(form: &mut Form) -> Option<AnyElement> {
    let agents = installed(form.cx)?;
    let mut rows = vec![form.toggle(
        "mcp-http",
        "mcp_http_enabled",
        Some(tr("For agents that take an address instead of a command. Only programs on this computer with the token can connect, web pages can't, and each agent still reads only what you choose under Agents.")),
    )];
    if form.settings.is_on("mcp_http_enabled") {
        let status = agents.read(form.cx).mcp().cloned();
        let (url, error) = status.map_or((None, None), |status| (status.url, status.error));
        rows.push(details(form, url, error));
    }
    Some(form.section(tr("MCP over HTTP"), None, rows))
}

fn details(form: &mut Form, url: Option<String>, error: Option<String>) -> AnyElement {
    let address = match (&error, &url) {
        (Some(error), _) => wrong(error.clone(), form.window),
        (None, Some(url)) => copy_field(form, "copy-mcp-address", url, tr("Copied")),
        (None, None) => form.note(tr("Starting…")),
    };
    let token = token(form, Server::Mcp, TOKEN);
    let secret = match &token {
        Some(Err(error)) => wrong(error.clone(), form.window),
        Some(Ok(token)) => copy_field(form, "copy-mcp-token", token, tr("Copied")),
        None => form.note("…".into()),
    };
    let now = port(&form.settings, MCP_PORT_SETTING).to_string();
    let field = form.text(PORT, &now, FieldLook::new(tr("Port"), ""), |text, cx| {
        let port = text.trim().parse::<u32>().ok();
        let port = port.filter(|port| (1024..=65535).contains(port));
        let port = port.ok_or_else(|| tr("Use a port from 1024 to 65535."))?;
        set(MCP_PORT_SETTING, port, cx);
        Ok(())
    });
    let field = labelled(tr("Port"), None, form.window).child(field.w(px(128.)));
    let config = url.zip(token.and_then(Result::ok));
    let copy = button("copy-mcp-http", tr("Copy config"), "CopyIcon", form.window)
        .debug_selector(|| "copy-mcp-http".into());
    let copy = off(copy, config.is_none()).when_some(config, |copy, (url, token)| {
        copy.on_click(form.cx.listener(move |view, _, _, cx| {
            let config = http_config(&url, &token);
            view.copied(config, tr("MCP configuration copied"), cx);
        }))
    });
    let new = text_button("new-mcp-token", tr("Regenerate token"), form.window).on_click(
        form.cx.listener(|_, _, _, cx| {
            let said = tr("New token in use. Agents with the old one need the new one.");
            renew(Server::Mcp, TOKEN, said, cx);
        }),
    );
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(address)
        .child(secret)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_end()
                .gap_2()
                .child(field)
                .child(copy)
                .child(new),
        )
        .into_any_element()
}
