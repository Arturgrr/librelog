use anlg_agent_access::{
    AgentActivityKind, AgentConnection, AgentUndo, get_connection, log_activity, open_connection,
};
use anlg_agent_setup::skills::SkillAgent;
use gpui::{SharedString, TestAppContext, VisualTestContext};
use serde_json::json;

use super::{agents::summary, cli::mcp_config, history::describe};
use crate::{
    agents::testing::FakeOutside,
    store::Store,
    views::{
        settings::{
            Page, open_part,
            tests::{Opened, opened},
        },
        tests::{OnAgents, until},
    },
};

fn computer(it: &mut Opened) -> FakeOutside {
    it.cx.update(|_, cx| cx.global::<OnAgents>().0.clone())
}

fn part(it: &mut Opened, part: &'static str) {
    it.cx
        .update(|_, cx| open_part(Page::Integrations, part, cx));
    it.cx.run_until_parked();
}

fn shown(it: &mut Opened, what: &'static str) {
    until(it.cx, what, |cx| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.debug_bounds(what).map(|_| ())
    });
}

fn on_clipboard(cx: &mut VisualTestContext) -> String {
    cx.read_from_clipboard()
        .and_then(|it| it.text())
        .unwrap_or_default()
}

fn agent(store: &Store, id: &str) -> Option<AgentConnection> {
    store.block_on(|db| async move { get_connection(db.pool(), id).await.ok() })
}

#[gpui::test]
fn the_command_is_installed_and_its_config_and_skill_given(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    let computer = computer(&mut it);
    computer.computer().skills = vec![(SkillAgent::ClaudeCode, false), (SkillAgent::Codex, true)];
    computer.computer().missing = vec![SkillAgent::Cursor];
    part(&mut it, "agents");
    shown(&mut it, "copy-mcp");
    until(it.cx, "the command that is missing", |cx| {
        it.view
            .read_with(cx, |view, _| view.kept.integrations.cli.clone())
    });
    it.cx.update(|window, _| window.refresh());
    it.click("copy-mcp");
    assert_eq!(on_clipboard(it.cx), "", "there is no command to run yet");
    it.click("install-cli");
    until(it.cx, "the command", |_| {
        computer.computer().cli_installed.then_some(())
    });
    until(it.cx, "its config", |cx| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let at = cx.debug_bounds("copy-mcp")?.center();
        cx.simulate_click(at, gpui::Modifiers::default());
        let command = "/home/ana/.local/bin/librelog-native-cli";
        (on_clipboard(cx) == mcp_config(command)).then_some(())
    });
    it.click("add-skill");
    // One that isn't here is listed, and can't be chosen.
    it.click("menu-3");
    assert!(it.cx.debug_bounds("menu-3").is_some());
    it.cx.simulate_keystrokes("up up up enter");
    until(it.cx, "the skills", |_| {
        let all = computer.computer().skills.iter().all(|(_, on)| *on);
        all.then_some(())
    });
}

#[gpui::test]
fn an_agent_reads_only_what_is_chosen(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.store
        .block_on(|db| async move {
            sqlx::query("INSERT INTO folders (id, path) VALUES ('f', 'Work/Clients')")
                .execute(db.pool())
                .await?;
            open_connection(db.pool(), "claude", "Claude").await?;
            anyhow::Ok(())
        })
        .unwrap();
    part(&mut it, "agents");
    shown(&mut it, "access-claude");
    it.click("access-claude");
    it.click("save-access");
    shown(&mut it, "save-access");
    it.click("field-agent-folder");
    it.cx.simulate_input("clie");
    shown(&mut it, "offered-Work/Clients");
    it.click("offered-Work/Clients");
    it.click("save-access");
    let store = it.store.clone();
    let scope = until(it.cx, "what it reads", |_| agent(&store, "claude")?.scope);
    assert_eq!(scope.meetings.folders, ["Work/Clients"]);
    assert_eq!(scope.meetings.whole_folders, ["Work/Clients"]);
    assert!(!scope.write_notes && !scope.annotations && !scope.control_recording);

    it.cx.update(|window, _| window.refresh());
    it.cx.run_until_parked();
    it.click("allow-claude");
    until(it.cx, "the agent turned off", |_| {
        (!agent(&store, "claude")?.enabled).then_some(())
    });
    it.click("remove-agent-claude");
    until(it.cx, "the agent removed", |_| {
        agent(&store, "claude").is_none().then_some(())
    });
}

#[gpui::test]
fn what_an_agent_changed_goes_back(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    let id = it
        .store
        .block_on(|db| async move {
            sqlx::query("INSERT INTO sessions (id, title) VALUES ('n', 'Novo')")
                .execute(db.pool())
                .await?;
            let agent = open_connection(db.pool(), "claude", "Claude").await?;
            let undo = AgentUndo::RenameNote {
                meeting_id: "n".into(),
                title: "Antes".into(),
            };
            let (tool, summary) = ("rename_note", "Renamed a note to Novo");
            let kind = AgentActivityKind::Write;
            anyhow::Ok(
                log_activity(
                    db.pool(),
                    &agent,
                    tool,
                    kind,
                    Some("n"),
                    summary,
                    Some(&undo),
                )
                .await?,
            )
        })
        .unwrap();
    part(&mut it, "history");
    let undo: &'static str = Box::leak(format!("undo-{id}").into_boxed_str());
    shown(&mut it, undo);
    it.click(undo);
    let store = it.store.clone();
    until(it.cx, "the name before", |_| {
        let title: String = store.block_on(|db| async move {
            sqlx::query_scalar("SELECT title FROM sessions WHERE id = 'n'")
                .fetch_one(db.pool())
                .await
                .unwrap()
        });
        (title == "Antes").then_some(())
    });
}

#[gpui::test]
fn the_api_takes_a_port_and_a_new_token(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    let computer = computer(&mut it);
    part(&mut it, "developers");
    // A free port, for the server really starts.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let values = [("local_transcription_api_port", json!(port))];
    it.cx
        .update(|_, cx| crate::views::settings::form::set_all(values, cx));
    it.click("switch-local-api");
    shown(&mut it, "copy-endpoint");
    it.click("copy-endpoint");
    assert_eq!(
        on_clipboard(it.cx),
        format!("http://127.0.0.1:{port}/v1/audio/transcriptions")
    );
    let copy = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let at = cx.debug_bounds("copy-api-token").unwrap().center();
        cx.simulate_click(at, gpui::Modifiers::default());
        let token = on_clipboard(cx);
        computer
            .computer()
            .secrets
            .values()
            .any(|it| *it == token)
            .then_some(token)
    };
    let first = until(it.cx, "the token", copy);
    it.click("new-api-token");
    until(it.cx, "another token", |cx| {
        copy(cx).filter(|token| *token != first)
    });
    it.click("field-api-upload");
    it.cx.simulate_keystrokes("secondary-a");
    it.cx.simulate_input("9999");
    it.click("save-api");
    it.click("field-api-upload");
    it.cx.simulate_keystrokes("secondary-a");
    it.cx.simulate_input("50");
    it.click("save-api");
    it.wait_for("local_transcription_api_max_upload_mb", 50.into());
    it.cx.update(|_, cx| {
        crate::views::settings::form::set("local_transcription_api_enabled", false, cx);
    });
}

#[gpui::test]
fn a_webhook_shows_its_secret_once(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    part(&mut it, "webhooks");
    it.click("field-webhook-url");
    it.cx.simulate_input("https://example.com/hook");
    it.click("add-webhook");
    shown(&mut it, "copy-webhook-secret");
    let store = it.store.clone();
    let hook = until(it.cx, "the webhook", |_| {
        let hooks = store
            .block_on(|db| async move { anlg_db_app::list_webhook_endpoints(db.pool()).await });
        hooks.unwrap().pop()
    });
    it.click("copy-webhook-secret");
    assert_eq!(on_clipboard(it.cx), hook.secret);
    it.cx.update(|window, _| window.refresh());
    it.cx.run_until_parked();
    assert!(it.cx.debug_bounds("copy-webhook-secret").is_none());
    let turn: &'static str = Box::leak(format!("turn-webhook-{}", hook.id).into_boxed_str());
    shown(&mut it, turn);
    it.click(turn);
    until(it.cx, "the webhook paused", |_| {
        let id = hook.id.clone();
        let hook = store
            .block_on(|db| async move { anlg_db_app::get_webhook_endpoint(db.pool(), &id).await });
        (!hook.unwrap()?.active).then_some(())
    });
}

#[gpui::test]
fn the_commands_of_the_hooks_are_stored_together(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    part(&mut it, "webhooks");
    it.click("switch-hooks");
    shown(&mut it, "field-hook_after_meeting");
    it.click("field-hook_after_meeting");
    it.cx.simulate_input("echo done");
    it.click("save-hooks");
    it.wait_for("hook_after_meeting", "echo done".into());
    it.wait_for("hook_timeout_seconds", 30.into());
}

#[test]
fn what_an_agent_did_is_said_in_the_language_of_the_app() {
    let said = |text: &str| describe(text);
    assert_eq!(said("Read a transcript page"), "Read a transcript page");
    assert_eq!(said("Listed 3 meetings"), "Listed meetings: 3");
    assert_eq!(
        said("Searched \"a 1 b\": 3 found"),
        "Searched \"a 1 b\": 3 found"
    );
    assert_eq!(
        said("Searched meetings: 3 found"),
        "Searched meetings: 3 found"
    );
    assert_eq!(said("Read the context of Read"), "Read the context of Read");
    assert_eq!(said("Read A 2 meetings"), "Read A 2 meetings");
    assert_eq!(said("Something later"), "Something later");
    assert_eq!(
        summary(None),
        SharedString::from("Reads nothing until you choose its access")
    );
}
