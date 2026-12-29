//! What other programs read and hear, with an agent that did a few things.

use std::path::Path;

use anlg_agent_access::{
    AgentActivityKind, AgentScope, AgentUndo, UpdateAgentConnection, log_activity, open_connection,
    update_connection,
};
use gpui::{HeadlessAppContext, WindowHandle};
use librelog_native::{
    agents::testing::FakeOutside,
    store::{Store, set_settings},
    ui::theme::Appearance,
    views::{
        Shell,
        settings::{Page, open_part},
    },
};
use serde_json::json;

use super::{capture, click, scroll, settle};

/// A computer with the command and two agents, whose servers don't start.
pub fn computer() -> FakeOutside {
    use anlg_agent_setup::skills::SkillAgent;
    let outside = FakeOutside::default();
    let mut computer = outside.computer();
    computer.cli_installed = true;
    computer.skills = vec![(SkillAgent::ClaudeCode, true), (SkillAgent::Codex, false)];
    drop(computer);
    outside
}

async fn seed(db: &anlg_db_core::Db) -> anyhow::Result<()> {
    let pool = db.pool();
    let claude = open_connection(pool, "claude", "Claude Code").await?;
    open_connection(pool, "codex", "Codex").await?;
    let mut scope = AgentScope {
        annotations: true,
        write_notes: true,
        ..AgentScope::default()
    };
    scope.meetings.folders = vec!["Trabalho".into(), "Trabalho/Clientes".into()];
    scope.meetings.whole_folders = vec!["Trabalho".into()];
    let scope = UpdateAgentConnection {
        scope: Some(scope),
        ..UpdateAgentConnection::default()
    };
    update_connection(pool, &claude.id, scope).await?;
    let undo = AgentUndo::RenameNote {
        meeting_id: "s1".into(),
        title: "Reunião".into(),
    };
    let done = [
        (
            "list_meetings",
            AgentActivityKind::Read,
            "Listed 12 meetings",
            None,
        ),
        (
            "get_meeting",
            AgentActivityKind::Read,
            "Read Lançamento",
            None,
        ),
        (
            "rename_note",
            AgentActivityKind::Write,
            "Renamed a note to Lançamento em janeiro",
            Some(&undo),
        ),
    ];
    for (tool, kind, summary, undo) in done {
        log_activity(pool, &claude, tool, kind, None, summary, undo).await?;
    }
    for (id, active, events, status) in [
        ("w1", 1, "[]", "200 OK"),
        ("w2", 0, r#"["note.enhanced"]"#, ""),
    ] {
        sqlx::query(
            "INSERT INTO webhook_endpoints
               (id, url, secret, events_json, active, last_delivery_at, last_delivery_status)
             VALUES (?1, 'https://example.com/' || ?1, 's', ?2, ?3, NULLIF(?4, ''), ?4)",
        )
        .bind(id)
        .bind(events)
        .bind(active)
        .bind(status)
        .execute(pool)
        .await?;
    }
    let at = (chrono::Utc::now() - chrono::Duration::hours(2)).to_rfc3339();
    let last = json!({ "at": at, "status": "success", "detail": "echo done" });
    let settings = [
        ("external_hooks_enabled", json!(true)),
        ("hook_after_meeting", json!("~/bin/publicar.sh")),
        ("external_hooks_last_run", json!(last.to_string())),
    ];
    set_settings(db, settings.map(|(key, value)| (key.to_owned(), value))).await
}

pub fn pages(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let name = format!("integrations-{name}-{}.png", appearance.name());
        capture(cx, window, &out.join(name));
    };
    let store = cx.update(|cx| cx.global::<Store>().clone());
    if appearance == Appearance::Dark {
        store.block_on(|db| async move { seed(&db).await }).unwrap();
    }
    let turn = |on: bool| {
        store
            .block_on(|db| async move {
                let keys = ["mcp_http_enabled", "local_transcription_api_enabled"];
                set_settings(&db, keys.map(|key| (key.to_owned(), json!(on)))).await
            })
            .unwrap();
    };
    for part in ["agents", "history", "webhooks"] {
        cx.update(|cx| open_part(Page::Integrations, part, cx));
        settle(cx);
        std::thread::sleep(std::time::Duration::from_millis(200));
        picture(cx, part);
        if part == "agents" {
            click(cx, window, 1046., 620.);
            picture(cx, "access");
            super::press(cx, window, "escape");
        }
    }
    turn(true);
    std::thread::sleep(std::time::Duration::from_millis(500));
    cx.update(|cx| open_part(Page::Integrations, "developers", cx));
    picture(cx, "developers");
    cx.update(|cx| {
        librelog_native::views::settings::open_settings(Page::General, Some("mcp-http"), cx);
    });
    settle(cx);
    scroll(cx, window, 900., 500., -2000.);
    picture(cx, "http");
    turn(false);
}
