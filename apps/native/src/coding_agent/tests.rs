use std::{sync::Arc, time::Duration};

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

use super::{
    CodingAgent, CodingAgents, Draft, RunningAgent, coding_agents, install, prepare,
    testing::FakeAgents,
};
use crate::{
    store::{self, Store},
    views::{Shell, tests::open},
};

/// Says how big its terminal is and what it was given, then repeats what is
/// typed until it hears "bye".
const SCRIPT: &str = r#"
for last in "$@"; do :; done
case "$last" in tui.*) ;; *) echo "task: $last" ;; esac
printf 'ready\a\n'
while read -r line; do
  case "$line" in
    bye) exit 3 ;;
    size) stty size ;;
    call) sleep 0.3; printf 'done\a\n' ;;
    *) echo "heard $line" ;;
  esac
done
"#;

struct Agents<'a> {
    _folder: tempfile::TempDir,
    _files: tempfile::TempDir,
    store: Store,
    agents: Entity<CodingAgents>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Agents<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        let files = tempfile::tempdir().unwrap();
        cx.update(|cx| install(Arc::new(FakeAgents::new(files.path(), SCRIPT)), cx));
        let (folder, store, _, cx): (_, _, Entity<Shell>, _) = open(cx);
        cx.simulate_resize(size(px(1200.), px(800.)));
        Self {
            agents: cx.update(|_, cx| coding_agents(cx)),
            _folder: folder,
            _files: files,
            store,
            cx,
        }
    }

    fn start(&mut self, draft: Draft) -> Entity<RunningAgent> {
        let folder = self._files.path().to_string_lossy().into_owned();
        self.cx.update(|_, cx| prepare(draft, cx));
        self.cx.run_until_parked();
        let started = self.cx.update(|_, cx| {
            self.agents
                .update(cx, |it, cx| it.run(CodingAgent::Codex, folder, cx))
        });
        started.detach();
        let agents = self.agents.clone();
        self.until("it runs", |cx| {
            cx.read(|cx| !agents.read(cx).running.is_empty())
        });
        self.cx.read(|cx| self.agents.read(cx).running[0].clone())
    }

    #[track_caller]
    fn until(&mut self, what: &str, mut is_so: impl FnMut(&mut VisualTestContext) -> bool) {
        for _ in 0..500 {
            self.cx.run_until_parked();
            if is_so(self.cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("never: {what}");
    }

    #[track_caller]
    fn says(&mut self, agent: &Entity<RunningAgent>, text: &str) {
        self.until(text, |cx| {
            agent.read_with(cx, |it, _| it.screen.text().contains(text))
        });
    }
}

#[gpui::test]
fn an_agent_works_in_the_window(cx: &mut TestAppContext) {
    let mut it = Agents::new(cx);
    let agent = it.start(Draft {
        task: "  Fix the tests ".into(),
        note: None,
    });
    it.says(&agent, "task: Fix the tests");
    it.says(&agent, "ready");
    it.cx
        .read(|cx| assert_eq!(it.agents.read(cx).draft, Draft::default()));
    // The person is looking at it.
    assert!(!agent.read_with(it.cx, |it, _| it.waiting));

    // As big as its place, with what is typed.
    let fit = agent.read_with(it.cx, |it, _| it.screen.size());
    assert!(fit.cols > 100 && fit.rows > 30, "{fit:?}");
    it.cx.simulate_input("size");
    it.cx.simulate_keystrokes("enter");
    it.says(&agent, &format!("{} {}", fit.rows, fit.cols));
    it.cx.simulate_input("café");
    it.cx.simulate_keystrokes("enter");
    it.says(&agent, "heard café");

    it.cx.simulate_input("bye");
    it.cx.simulate_keystrokes("enter");
    let ended = agent.clone();
    it.until("it ends", |cx| {
        ended.read_with(cx, |it, _| it.exited == Some(3))
    });
    // An ended one goes without a question.
    let close = it.cx.debug_bounds("close-agent-0").unwrap();
    it.cx.simulate_click(close.center(), Modifiers::default());
    it.cx
        .read(|cx| assert!(it.agents.read(cx).running.is_empty()));
}

#[gpui::test]
fn an_agent_asks_for_who_looks_elsewhere(cx: &mut TestAppContext) {
    let mut it = Agents::new(cx);
    let agent = it.start(Draft::default());
    it.says(&agent, "ready");
    it.cx.simulate_input("call");
    it.cx.simulate_keystrokes("enter");
    it.cx
        .update(|_, cx| it.agents.update(cx, |it, cx| it.select(None, cx)));
    let asks = agent.clone();
    it.until("it asks", |cx| asks.read_with(cx, |it, _| it.waiting));
    let tab = it.cx.debug_bounds("agent-0").unwrap();
    it.cx.simulate_click(tab.center(), Modifiers::default());
    assert!(!agent.read_with(it.cx, |it, _| it.waiting));

    // One that runs is only closed after a yes.
    let close = it.cx.debug_bounds("close-agent-0").unwrap();
    it.cx.simulate_click(close.center(), Modifiers::default());
    it.cx
        .read(|cx| assert_eq!(it.agents.read(cx).running.len(), 1));
    let yes = it.cx.debug_bounds("dialog-confirm").unwrap();
    it.cx.simulate_click(yes.center(), Modifiers::default());
    it.cx
        .read(|cx| assert!(it.agents.read(cx).running.is_empty()));
}

#[gpui::test]
fn an_agent_reads_the_meeting_unless_it_is_sensitive(cx: &mut TestAppContext) {
    let mut it = Agents::new(cx);
    let db = it.store.db();
    let sensitive = it.store.runtime().block_on(async {
        let (open, kept) = (
            store::create_note(&db, "").await.unwrap(),
            store::create_note(&db, "").await.unwrap(),
        );
        for (id, title, sensitive) in [(&open, "Plans", false), (&kept, "Secret", true)] {
            sqlx::query("UPDATE sessions SET title = ?, sensitive = ? WHERE id = ?")
                .bind(title)
                .bind(sensitive)
                .bind(id)
                .execute(db.pool())
                .await
                .unwrap();
        }
        (open, kept)
    });
    let (open, kept) = sensitive;
    let folder = it._files.path().to_string_lossy().into_owned();
    let run = |it: &mut Agents, note: String| {
        let folder = folder.clone();
        let started = it.cx.update(|_, cx| {
            it.agents.update(cx, |it, cx| {
                it.draft.note = Some((note, "Plans".into()));
                it.run(CodingAgent::Codex, folder, cx)
            })
        });
        it.store.runtime().block_on(async {
            tokio::time::sleep(Duration::from_millis(300)).await;
        });
        it.cx.run_until_parked();
        it.cx.foreground_executor().block_test(started)
    };
    assert!(run(&mut it, kept).is_err());
    it.cx
        .read(|cx| assert!(it.agents.read(cx).running.is_empty()));
    assert_eq!(run(&mut it, open), Ok(()));
    let agent = it.cx.read(|cx| it.agents.read(cx).running[0].clone());
    it.says(&agent, "The Librelog meeting this is about");
    let id = agent.read_with(it.cx, |it, _| it.id.clone());
    let given = it._files.path().join("files").join(id).join("meeting.md");
    assert!(std::fs::read_to_string(given).unwrap().contains("Plans"));
}
