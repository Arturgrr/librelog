//! The MCP servers whose tools the assistant can use.

use std::{collections::HashMap, path::Path, sync::Arc};

use anlg_mcp_client::{McpTool, McpTransport, import_servers};
use gpui::{AnyElement, App, Context, SharedString, div, prelude::*, px};
use uuid::Uuid;

use super::super::{
    SettingsView,
    form::{FieldLook, Form, chosen},
};
use super::assistant::store_list;
use crate::{
    assistant::{
        assistant,
        servers::{Ask, McpServer, SETTING, pairs_of, split_command},
    },
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{
            TEXT_XS, checkbox, icon_button, mono, primary_button, raise, segment, segments,
            text_button,
        },
        controls::switch,
        theme::{MEDIUM, radius, theme},
    },
};

const NAME: &str = "server-name";
const TARGET: &str = "server-target";
const EXTRA: &str = "server-extra";

#[derive(Default)]
pub struct Kept {
    /// The one that is being added.
    adding: Option<Adding>,
    /// What each server that is on said about its tools.
    listed: HashMap<String, Listed>,
    /// How many were added from other apps.
    imported: Option<usize>,
}

#[derive(Clone, Copy, Default)]
struct Adding {
    is_address: bool,
    /// It was tried, so what is wrong shows.
    tried: bool,
}

enum Listed {
    Connecting,
    Tools(Arc<Vec<McpTool>>),
    Failed(SharedString),
}

fn change(change: impl FnOnce(&mut Vec<McpServer>), cx: &mut App) {
    let mut list = McpServer::all(&chosen(cx));
    change(&mut list);
    store_list(SETTING, &list, cx);
}

fn change_one(id: &str, one: impl FnOnce(&mut McpServer), cx: &mut App) {
    change(
        |list| {
            if let Some(server) = list.iter_mut().find(|it| it.id == id) {
                one(server);
            }
        },
        cx,
    );
}

fn disconnect(view: &mut SettingsView, id: &str, cx: &mut Context<SettingsView>) {
    view.kept.servers.listed.remove(id);
    assistant(cx).read(cx).servers().disconnect(id);
}

/// Asks a server that is on for its tools, once.
fn look(view: &mut SettingsView, server: &McpServer, cx: &mut Context<SettingsView>) {
    if view.kept.servers.listed.contains_key(&server.id) {
        return;
    }
    let listed = &mut view.kept.servers.listed;
    listed.insert(server.id.clone(), Listed::Connecting);
    let tools = assistant(cx).read(cx).servers().tools(server);
    let id = server.id.clone();
    cx.spawn(async move |this, cx| {
        let answer = tools.await;
        let _ = this.update(cx, |view, cx| {
            let Some(listed) = view.kept.servers.listed.get_mut(&id) else {
                return;
            };
            *listed = match answer {
                Ok(Ok(tools)) => Listed::Tools(tools),
                Ok(Err(why)) => Listed::Failed(why.into()),
                Err(error) => {
                    tracing::error!(%error, "an MCP server was not asked");
                    Listed::Failed(tr("Something went wrong"))
                }
            };
            cx.notify();
        });
    })
    .detach();
}

/// Adds, turned off, the servers of Codex and Claude Code in this home folder.
pub fn import(home: &Path, view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let known = McpServer::all(&chosen(cx));
    let found = import_servers(home).into_iter().map(|found| found.server);
    let found: Vec<_> = found
        .filter(|server| known.iter().all(|it| it.id != server.id))
        .map(|server| McpServer::new(server.id, server.name, server.transport))
        .collect();
    view.kept.servers.imported = Some(found.len());
    if !found.is_empty() {
        change(|list| list.extend(found), cx);
    }
    cx.notify();
}

fn add(view: &mut SettingsView, adding: Option<Adding>, cx: &mut Context<SettingsView>) {
    if adding.is_none() || view.kept.servers.adding.is_none() {
        for field in [NAME, TARGET, EXTRA] {
            view.fields.remove(field);
        }
    }
    view.kept.servers.adding = adding;
    cx.notify();
}

fn target_problem(is_address: bool, target: &str) -> Option<SharedString> {
    let target = target.to_lowercase();
    if !is_address {
        return split_command(&target)
            .is_empty()
            .then(|| tr("Write the command."));
    }
    if target.is_empty() {
        return Some(tr("Write the URL."));
    }
    let is_web = target.starts_with("http://") || target.starts_with("https://");
    (!is_web).then(|| tr("The URL starts with http:// or https://."))
}

fn save(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(adding) = view.kept.servers.adding else {
        return;
    };
    let name = view.typed_in(NAME, cx);
    let target = view.typed_in(TARGET, cx);
    if name.is_empty() || target_problem(adding.is_address, &target).is_some() {
        let tried = Adding {
            tried: true,
            ..adding
        };
        return add(view, Some(tried), cx);
    }
    let extra = pairs_of(&view.typed_in(EXTRA, cx));
    let transport = if adding.is_address {
        McpTransport::Http {
            url: target,
            headers: extra,
        }
    } else {
        let mut words = split_command(&target).into_iter();
        McpTransport::Stdio {
            command: words.next().unwrap_or_default(),
            args: words.collect(),
            env: extra,
        }
    };
    let server = McpServer::new(Uuid::new_v4().to_string(), name, transport);
    change(|list| list.push(server), cx);
    add(view, None, cx);
}

pub fn section(form: &mut Form) -> AnyElement {
    let list = McpServer::all(&form.settings);
    let mut rows: Vec<_> = list.iter().map(|server| row(form, server)).collect();
    rows.push(match form.view.kept.servers.adding {
        Some(adding) => server_form(form, adding),
        None => buttons(form),
    });
    let rows = div().flex().flex_col().gap_2().children(rows);
    let section = form.section(
        tr("MCP servers"),
        Some(tr("Let the chat use tools from your own MCP servers. A command runs on this computer with your permissions, so add only servers you trust. Servers start turned off, and the chat asks before a tool that can change something.")),
        vec![rows.into_any_element()],
    );
    form.found("mcp-servers", div().child(section))
}

fn buttons(form: &mut Form) -> AnyElement {
    let new = text_button("add-server", tr("Add server"), form.window).on_click(
        form.cx
            .listener(|view, _, _, cx| add(view, Some(Adding::default()), cx)),
    );
    let bring = text_button(
        "import-servers",
        tr("Import from Codex and Claude Code"),
        form.window,
    )
    .on_click(form.cx.listener(|view, _, _, cx| {
        if let Some(home) = dirs::home_dir() {
            import(&home, view, cx);
        }
    }));
    let said = form.view.kept.servers.imported.map(|count| match count {
        0 => tr("No new servers found."),
        count => fill(tr("Added {0}, turned off."), "0", &count.to_string()),
    });
    let colors = theme(form.window);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(new)
        .child(bring)
        .children(said.map(|said| {
            div()
                .id("servers-imported")
                .a11y_status(said.clone(), false)
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(said)
        }))
        .into_any_element()
}

fn row(form: &mut Form, server: &McpServer) -> AnyElement {
    if server.enabled {
        look(form.view, server, form.cx);
    }
    let colors = theme(form.window);
    let (turned, removed, on) = (server.id.clone(), server.id.clone(), server.enabled);
    let turn = switch(
        SharedString::from(format!("use-server-{}", server.name)),
        fill(tr("Use {0} in the chat"), "0", &server.name),
        on,
        true,
        form.window,
    )
    .on_click(form.cx.listener(move |view, _, _, cx| {
        if on {
            disconnect(view, &turned, cx);
        }
        change_one(&turned, |server| server.enabled = !on, cx);
    }));
    let remove = icon_button(
        SharedString::from(format!("remove-server-{}", server.name)),
        fill(tr("Remove {0}"), "0", &server.name),
        "TrashIcon",
        form.window,
    )
    .on_click(form.cx.listener(move |view, _, _, cx| {
        disconnect(view, &removed, cx);
        change(|list| list.retain(|it| it.id != removed), cx);
    }));
    div()
        .px_3()
        .py_2()
        .rounded(radius::MD)
        .border_1()
        .border_color(colors.border_base)
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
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
                                .child(SharedString::from(server.name.clone())),
                        )
                        .child(
                            mono(
                                server
                                    .target()
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" "),
                            )
                            .truncate()
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .text_color(colors.text_muted),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(turn)
                        .child(remove),
                ),
        )
        .when(on, |view| view.child(tools(form, server)))
        .into_any_element()
}

/// A box to tick with what it is for beside it.
fn tick(
    form: &Form,
    id: String,
    label: SharedString,
    on: bool,
    text: impl IntoElement,
    pick: impl Fn(&mut App) + 'static,
) -> AnyElement {
    let id = SharedString::from(id);
    div()
        .debug_selector(|| id.to_string())
        .id(id.clone())
        .flex()
        .items_start()
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, _, cx| pick(cx))
        .child(
            checkbox(
                SharedString::from(format!("{id}-box")),
                label,
                on,
                form.window,
            )
            .mt(px(1.)),
        )
        .child(div().min_w_0().flex_1().child(text))
        .into_any_element()
}

fn tools(form: &Form, server: &McpServer) -> AnyElement {
    let colors = theme(form.window);
    let always = server.ask == Ask::Always;
    let id = server.id.clone();
    let asks = tr("Ask before every call, also for tools the server marks read-only");
    let ask = tick(
        form,
        format!("ask-always-{}", server.name),
        asks.clone(),
        always,
        asks,
        move |cx| {
            let ask = if always { Ask::Writes } else { Ask::Always };
            change_one(&id, |server| server.ask = ask, cx);
        },
    );
    let list = match form.view.kept.servers.listed.get(&server.id) {
        None | Some(Listed::Connecting) => {
            div().text_color(colors.text_muted).child(tr("Connecting…"))
        }
        Some(Listed::Failed(why)) => div().text_color(colors.danger).child(why.clone()),
        Some(Listed::Tools(tools)) => {
            let tools = tools.iter().map(|tool| {
                let on = !server.disabled.contains(&tool.name);
                let title = SharedString::from(tool.title.clone().unwrap_or(tool.name.clone()));
                let about = tool.description.clone().filter(|it| !it.is_empty());
                let text = div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .child(div().font_weight(MEDIUM).child(title.clone()))
                            .when(!tool.read_only, |view| {
                                view.child(
                                    div()
                                        .text_color(colors.text_muted)
                                        .child(tr("(asks first)")),
                                )
                            }),
                    )
                    .children(about.map(|about| {
                        div()
                            .text_color(colors.text_muted)
                            .line_clamp(2)
                            .child(SharedString::from(about))
                    }));
                let (id, name) = (server.id.clone(), tool.name.clone());
                let row = format!("use-tool-{}-{}", server.name, tool.name);
                tick(form, row, title, on, text, move |cx| {
                    change_one(
                        &id,
                        |server| {
                            server.disabled.retain(|it| *it != name);
                            if on {
                                server.disabled.push(name.clone());
                            }
                        },
                        cx,
                    );
                })
            });
            div().flex().flex_col().gap_1().children(tools)
        }
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .child(ask)
        .child(list)
        .into_any_element()
}

fn server_form(form: &mut Form, adding: Adding) -> AnyElement {
    let is_address = adding.is_address;
    let look = FieldLook::new(tr("Name"), tr("Name, such as Linear"));
    let name = form.entry(NAME, "", look, save);
    let look = if is_address {
        FieldLook::new(tr("URL"), "https://example.com/mcp")
    } else {
        FieldLook::new(
            tr("Command"),
            "npx -y @modelcontextprotocol/server-everything",
        )
    };
    let target = form.entry(TARGET, "", look, save);
    let look = if is_address {
        FieldLook::new(
            tr("HTTP headers"),
            tr("Headers, one per line: Authorization: Bearer …"),
        )
    } else {
        FieldLook::new(
            tr("Environment variables"),
            tr("Environment variables, one per line: API_KEY=…"),
        )
    };
    let extra = form.entry(EXTRA, "", look.rows(3), save);
    let (typed_name, typed_target) = (
        form.view.typed_in(NAME, form.cx),
        form.view.typed_in(TARGET, form.cx),
    );
    let colors = theme(form.window);
    let problem = |id: &'static str, why: Option<SharedString>| {
        why.filter(|_| adding.tried).map(|why| {
            div()
                .debug_selector(|| id.into())
                .id(id)
                .a11y_status(why.clone(), true)
                .text_size(TEXT_XS)
                .text_color(colors.danger)
                .child(why)
        })
    };
    let name_problem = typed_name.is_empty().then(|| tr("Give it a name."));
    let kinds = [
        ("server-command", tr("Command"), false),
        ("server-address", tr("URL"), true),
    ]
    .map(|(id, label, address)| {
        segment(id, label, is_address == address, form.window)
            .debug_selector(|| id.into())
            .on_click(form.cx.listener(move |view, _, _, cx| {
                // The two are typed in fields that say different things.
                for field in [TARGET, EXTRA] {
                    view.fields.remove(field);
                }
                let adding = Adding {
                    is_address: address,
                    tried: false,
                };
                add(view, Some(adding), cx);
            }))
    });
    let kinds = segments(tr("MCP servers"), form.window).children(kinds);
    let buttons = div()
        .flex()
        .justify_end()
        .gap_2()
        .child(
            text_button("leave-server", tr("Cancel"), form.window)
                .on_click(form.cx.listener(|view, _, _, cx| add(view, None, cx))),
        )
        .child(
            primary_button("save-server", tr("Add"), form.window)
                .on_click(form.cx.listener(|view, _, _, cx| save(view, cx))),
        );
    raise(div(), form.window)
        .bg(colors.card)
        .p_3()
        .rounded(radius::MD)
        .flex()
        .flex_col()
        .gap_3()
        .child(name)
        .children(problem("server-name-problem", name_problem))
        .child(div().flex().child(kinds))
        .child(target)
        .children(problem(
            "server-target-problem",
            target_problem(is_address, &typed_target),
        ))
        .child(extra)
        .child(buttons)
        .into_any_element()
}
