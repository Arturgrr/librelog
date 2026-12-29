use anlg_agent_setup::cli::{EmbeddedCliState, EmbeddedCliStatus};
use gpui::{AnyElement, App, Context, div, prelude::*, px};
use serde_json::json;

use super::{ask, installed, off, outside, sign, tell, tool};
use crate::{
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, button, primary_button, text_button},
        controls::select_button,
        theme::theme,
    },
    views::{
        menu::MenuItem,
        settings::{SettingsView, form::Form},
    },
};

const INSTALL: &str = "install-cli";

pub fn mcp_config(command: &str) -> String {
    let args = ["mcp", "--choose-access"];
    let config = json!({ "mcpServers": { "librelog": { "command": command, "args": args } } });
    serde_json::to_string_pretty(&config).unwrap_or_default()
}

pub fn section(form: &mut Form) -> Option<AnyElement> {
    installed(form.cx)?;
    let rows = vec![command(form), server(form), skills(form)];
    Some(form.section(tr("CLI & MCP"), None, rows))
}

fn is_installed(status: Option<&EmbeddedCliStatus>) -> bool {
    status.is_some_and(|status| status.state == EmbeddedCliState::Installed)
}

fn install(view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(outside) = outside(cx) else {
        return;
    };
    view.kept.integrations.installing = true;
    ask(
        cx,
        move || outside.install_cli(),
        |view, status, cx| {
            view.kept.integrations.installing = false;
            let status = match status {
                Ok(status) => status,
                Err(error) => return view.failed(error, cx),
            };
            if status.state == EmbeddedCliState::Installed {
                view.said(
                    fill(tr("{0} is ready to use"), "0", &status.command_name),
                    cx,
                );
            } else {
                let failed = tr("{0} could not be installed");
                let why = status.details.clone().map(Into::into);
                let why = why.unwrap_or_else(|| fill(failed, "0", &status.command_name));
                view.failed(why, cx);
            }
            view.kept.integrations.cli = Some(status);
        },
    );
    cx.notify();
}

fn command(form: &mut Form) -> AnyElement {
    let colors = theme(form.window);
    let kept = &form.view.kept.integrations;
    let status = kept.cli.clone();
    let there = is_installed(status.as_ref());
    let can = !kept.installing
        && status.as_ref().is_some_and(|status| {
            status.supported
                && !matches!(
                    status.state,
                    EmbeddedCliState::ResourceMissing | EmbeddedCliState::Conflict
                )
        });
    let about = match &status {
        None => Some(form.note(tr("Checking…"))),
        Some(_) if there => None,
        Some(status) => {
            let text = match status.state {
                EmbeddedCliState::Missing => tr("Not installed"),
                _ => status
                    .details
                    .clone()
                    .map_or_else(|| tr("Unavailable"), Into::into),
            };
            let dot = if status.state == EmbeddedCliState::Conflict {
                colors.text_base
            } else {
                colors.text_faint
            };
            Some(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .text_color(colors.text_muted)
                    .child(div().mt_1().size_2().flex_shrink_0().rounded_full().bg(dot))
                    .child(div().min_w_0().child(text))
                    .into_any_element(),
            )
        }
    };
    let label = if there {
        tr("Reinstall")
    } else {
        tr("Install")
    };
    let install = off(primary_button(INSTALL, label, form.window), !can).when(can, |view| {
        view.on_click(form.cx.listener(|view, _, _, cx| install(view, cx)))
    });
    let title = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(tr("Librelog CLI"))
        .when(there, |view| {
            view.child(
                div()
                    .id("cli-installed")
                    .a11y_status(tr("Installed"), false)
                    .child(sign("CheckmarkCircle02Icon", form.window)),
            )
        });
    let row = tool(title, about, vec![install.into_any_element()]);
    form.found("librelog-cli", div().child(row))
}

fn save_bundle(command: String, view: &mut SettingsView, cx: &mut Context<SettingsView>) {
    let Some(agents) = installed(cx) else {
        return;
    };
    let folder = dirs::document_dir().or_else(dirs::home_dir);
    let chosen = cx.prompt_for_new_path(&folder.unwrap_or_default(), Some("librelog.mcpb"));
    view.kept.integrations.saving_bundle = true;
    let written = cx.spawn(async move |_, cx| match chosen.await {
        Ok(Ok(Some(file))) => {
            let file = if file.extension().is_some() {
                file
            } else {
                file.with_extension("mcpb")
            };
            let write = cx.update(|cx: &mut App| agents.read(cx).write_bundle(file, command, cx));
            write.await.map(|()| true)
        }
        Ok(Err(error)) => Err(error.to_string()),
        _ => Ok(false),
    });
    tell(cx, written, |view, saved, cx| {
        view.kept.integrations.saving_bundle = false;
        match saved {
            Ok(true) => view.said(tr("MCP bundle saved"), cx),
            Ok(false) => {}
            Err(error) => view.failed(error, cx),
        }
    });
    cx.notify();
}

fn server(form: &mut Form) -> AnyElement {
    let kept = &form.view.kept.integrations;
    let there = is_installed(kept.cli.as_ref());
    let path = kept.cli.as_ref().map(|status| status.install_path.clone());
    let path = path.unwrap_or_default();
    let saving = kept.saving_bundle;
    let config = mcp_config(&path);
    let can_save = there && !saving;
    let save = text_button("save-mcpb", tr("Save .mcpb"), form.window);
    let save = off(save, !can_save).when(can_save, |view| {
        view.on_click(
            form.cx
                .listener(move |view, _, _, cx| save_bundle(path.clone(), view, cx)),
        )
    });
    let copy = button("copy-mcp", tr("Copy config"), "CopyIcon", form.window)
        .debug_selector(|| "copy-mcp".into());
    let copy = off(copy, !there).when(there, |view| {
        view.on_click(form.cx.listener(move |view, _, _, cx| {
            view.copied(config.clone(), tr("MCP configuration copied"), cx);
        }))
    });
    let about = form.note(tr("Copy the config into an agent, or save the .mcpb file and open it with Claude Desktop to install in one click."));
    let buttons = vec![save.into_any_element(), copy.into_any_element()];
    let row = tool(tr("MCP server"), Some(about), buttons);
    form.found("mcp-server", div().child(row))
}

fn teach(
    agents: Vec<anlg_agent_setup::skills::SkillAgent>,
    view: &mut SettingsView,
    cx: &mut Context<SettingsView>,
) {
    let Some(outside) = outside(cx).filter(|_| !agents.is_empty()) else {
        return;
    };
    view.kept.integrations.teaching = true;
    ask(
        cx,
        move || {
            let taught: Result<Vec<_>, _> = agents
                .into_iter()
                .map(|agent| outside.install_skill(agent))
                .collect();
            Ok((taught, outside.skills()?))
        },
        |view, done, cx| {
            view.kept.integrations.teaching = false;
            let taught = match done {
                Ok((taught, skills)) => {
                    view.kept.integrations.skills = skills;
                    taught
                }
                Err(error) => Err(error),
            };
            match taught.as_deref() {
                Ok([one]) => view.said(
                    fill(tr("Librelog skill added to {0}"), "0", &one.display_name),
                    cx,
                ),
                Ok(all) => {
                    let count = all.len().to_string();
                    view.said(
                        fill(tr("Librelog skill added to {0} agents"), "0", &count),
                        cx,
                    );
                }
                Err(error) => view.failed(error.clone(), cx),
            }
        },
    );
    cx.notify();
}

fn skills(form: &mut Form) -> AnyElement {
    let kept = &form.view.kept.integrations;
    let (skills, teaching) = (kept.skills.clone(), kept.teaching);
    let can = !skills.is_empty() && !teaching;
    let anchor = form
        .view
        .anchors
        .entry("add-skill".into())
        .or_default()
        .clone();
    let (at, overlays, view) = (
        anchor.clone(),
        form.view.overlays.clone(),
        form.cx.weak_entity(),
    );
    let label = tr("Add skill to…");
    let pick =
        select_button("add-skill", label.clone(), label, false, form.window).child(anchor.track());
    let pick = off(pick, !can).when(can, |pick| {
        pick.on_click(move |_, window, cx| {
            let teach = |agents: Vec<_>| {
                let view = view.clone();
                move |_: &mut gpui::Window, cx: &mut App| {
                    let agents = agents.clone();
                    let _ = view.update(cx, |view, cx| teach(agents, view, cx));
                }
            };
            let all: Vec<_> = skills
                .iter()
                .filter(|skill| skill.detected)
                .map(|skill| skill.agent)
                .collect();
            let nobody = all.is_empty();
            let mut items =
                vec![MenuItem::choice(tr("Install to all agents"), false, teach(all)).off(nobody)];
            for (at, skill) in skills.iter().enumerate() {
                let name = skill.display_name.clone().into();
                let item = MenuItem::choice(name, skill.installed, teach(vec![skill.agent]))
                    .off(!skill.detected);
                items.push(if at == 0 { item.apart() } else { item });
            }
            overlays.update(cx, |it, cx| it.open_menu(items, at.below(), window, cx));
        })
    });
    let about = form.note(tr(
        "Teach coding agents when and how to use the Librelog CLI and MCP",
    ));
    let row = tool(
        tr("Agent skills"),
        Some(about),
        vec![pick.into_any_element()],
    );
    form.found("agent-skills", div().child(row))
}
