use std::{path::Path, sync::Arc, time::Duration};

use gpui::{HeadlessAppContext, WindowHandle};
use librelog_native::{
    coding_agent::{self, CodingAgent, Draft, FOLDER, coding_agents, prepare, testing::FakeAgents},
    main_window,
    preferences::preferences,
    ui::theme::Appearance,
    views::{
        Shell,
        settings::{Page, open_settings},
    },
};

use super::{capture, scroll, settle};

const SCRIPT: &str = r"
printf '\033[38;5;208m╭──────────────────────────────────────╮\r\n'
printf '│\033[0m \033[1mAgent\033[0m \033[2mv1.0\033[0m                           \033[38;5;208m│\r\n'
printf '╰──────────────────────────────────────╯\033[0m\r\n\r\n'
printf '> Write the tasks of the meeting in \033[36mTODO.md\033[0m\r\n\r\n'
printf '\033[32m●\033[0m \033[1mUpdate\033[0m(TODO.md)\r\n'
printf '  \033[41m- Old task      \033[0m\r\n  \033[42;30m+ Call the client\033[0m\r\n\r\n'
printf 'Do you want to make this edit?\r\n\033[7m 1. Yes \033[0m\r\n 2. No\r\n\r\n> '
exec cat
";

/// The form of a new agent, one that works, and the settings.
pub fn pages(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().join("website");
    std::fs::create_dir(&work).unwrap();
    let work = work.to_string_lossy().into_owned();
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let path = out.join(format!("{name}-{}.png", appearance.name()));
        capture(cx, window, &path);
    };
    cx.update(|cx| {
        main_window::follow(window, cx);
        coding_agent::install(Arc::new(FakeAgents::new(folder.path(), SCRIPT)), cx);
        let chosen = [(FOLDER, work.clone().into())];
        preferences(cx).update(cx, |it, cx| it.set(chosen, cx));
        let draft = Draft {
            task: "Write the tasks of the meeting in TODO.md".into(),
            note: Some(("none".into(), "Weekly planning".into())),
        };
        prepare(draft, cx);
    });
    picture(cx, "coding-new");
    cx.update(|cx| {
        coding_agents(cx).update(cx, |it, cx| {
            it.draft.note = None;
            for agent in [CodingAgent::Codex, CodingAgent::ClaudeCode] {
                it.run(agent, work.clone(), cx).detach();
            }
        });
    });
    for _ in 0..5 {
        settle(cx);
        std::thread::sleep(Duration::from_millis(200));
    }
    cx.update(|cx| {
        coding_agents(cx).update(cx, |it, cx| {
            it.running[0].update(cx, |it, _| it.waiting = true);
            cx.notify();
        });
    });
    picture(cx, "coding-terminal");
    cx.update(|cx| {
        coding_agents(cx).update(cx, |it, cx| {
            for id in it
                .running
                .iter()
                .map(|it| it.read(cx).id.clone())
                .collect::<Vec<_>>()
            {
                it.close(&id, cx);
            }
        });
        open_settings(Page::Integrations, Some("coding-agent"), cx);
    });
    settle(cx);
    scroll(cx, window, 800., 600., -3000.);
    picture(cx, "coding-settings");
}
