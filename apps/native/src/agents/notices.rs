//! Says when an agent answers an annotation, resolves it or edits a note.

use std::time::Duration;

use anlg_agent_access::{ListAgentActivityInput, list_activity};
use gpui::{App, Context, SharedString, Task};

use super::{Agents, control::show_action};
use crate::{
    flags,
    i18n::{fill, tr},
    main_window,
    store::Store,
    views::settings::{Page, describe_agent_change, open_part},
};

const EVERY: Duration = Duration::from_secs(30);
const SEEN: &str = "AgentNoticesSeen";
const MOST: u32 = 20;

struct Change {
    agent: String,
    summary: String,
    at: i64,
}

/// What agents changed since then, the oldest first.
async fn changes(db: &anlg_db_core::Db, since: i64) -> anyhow::Result<Vec<Change>> {
    let input = ListAgentActivityInput {
        writes: true,
        limit: Some(MOST),
        ..ListAgentActivityInput::default()
    };
    let mut changes: Vec<_> = list_activity(db.pool(), input)
        .await?
        .into_iter()
        // The app shows these as they happen.
        .filter(|it| !matches!(it.tool.as_str(), "control_recording" | "propose_live_item"))
        .filter_map(|it| {
            let at = chrono::DateTime::parse_from_rfc3339(&it.created_at).ok()?;
            Some(Change {
                agent: it.connection_name,
                summary: it.summary,
                at: at.timestamp_millis(),
            })
        })
        .filter(|it| it.at > since)
        .collect();
    changes.sort_by_key(|it| it.at);
    Ok(changes)
}

fn words(changes: &[Change]) -> Option<SharedString> {
    let last = changes.last()?;
    let (title, about) = if changes.len() == 1 {
        (describe_agent_change(&last.summary), last.agent.clone())
    } else {
        let count = changes.len().to_string();
        (
            fill(tr("Agents made {0} changes"), "0", &count),
            describe_agent_change(&last.summary).to_string(),
        )
    };
    Some(format!("{title} · {about}").into())
}

fn see(cx: &mut App) {
    open_part(Page::Integrations, "history", cx);
}

pub(super) fn follow(cx: &mut Context<Agents>) -> Task<()> {
    let store = cx.global::<Store>().clone();
    let now = chrono::Utc::now().timestamp_millis();
    let mut seen = flags::get(store.profile(), SEEN).unwrap_or(now);
    cx.spawn(async move |this, cx| {
        loop {
            let found = store.spawn(move |db| async move { changes(&db, seen).await });
            match found.await {
                Ok(Ok(changes)) => {
                    if let (Some(text), Some(last)) = (words(&changes), changes.last()) {
                        let told = this.update(cx, |_, cx| {
                            let there = main_window::window(cx).is_some();
                            if there {
                                show_action(text, see, cx);
                            }
                            there
                        });
                        match told {
                            Ok(true) => {
                                seen = last.at;
                                if let Err(error) = flags::set(store.profile(), SEEN, seen) {
                                    tracing::warn!(%error, "what was told is not remembered");
                                }
                            }
                            // It waits for a window to say it in.
                            Ok(false) => {}
                            Err(_) => return,
                        }
                    }
                }
                failed => {
                    tracing::warn!(error = ?failed.map(|it| it.err()), "the changes of agents were not read");
                }
            }
            if this.update(cx, |_, _| ()).is_err() {
                return;
            }
            cx.background_executor().timer(EVERY).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use anlg_agent_access::{AgentActivityKind, log_activity, open_connection};
    use gpui::{Modifiers, TestAppContext};

    use super::*;
    use crate::views::tests::{open, until};

    fn log(store: &Store, tool: &'static str, kind: AgentActivityKind, summary: &'static str) {
        store
            .block_on(|db| async move {
                let agent = open_connection(db.pool(), "claude", "Claude").await?;
                log_activity(db.pool(), &agent, tool, kind, None, summary, None).await?;
                anyhow::Ok(())
            })
            .unwrap();
    }

    #[gpui::test]
    fn what_agents_changed_is_said_once(cx: &mut TestAppContext) {
        let (_folder, store, shell, cx) = open(cx);
        let read = |since| {
            let found = store.block_on(|db| async move { changes(&db, since).await });
            found.unwrap()
        };
        cx.run_until_parked();
        // Neither what was only read nor what the app shows by itself.
        log(
            &store,
            "get_meeting",
            AgentActivityKind::Read,
            "Exported a meeting",
        );
        let write = || AgentActivityKind::Write;
        log(&store, "control_recording", write(), "Started recording");
        assert!(words(&read(0)).is_none());
        log(&store, "add_note", write(), "Added to a note");
        let one = read(0);
        assert_eq!(&*words(&one).unwrap(), "Added to a note · Claude");
        // Two within a millisecond would be told as one.
        std::thread::sleep(Duration::from_millis(2));
        log(
            &store,
            "resolve_annotation",
            write(),
            "Resolved an annotation",
        );
        let two = read(0);
        assert_eq!(
            &*words(&two).unwrap(),
            "Agents made 2 changes · Resolved an annotation"
        );
        assert_eq!(read(one[0].at).len(), 1);

        until(cx, "the notice", |cx| {
            cx.update(|window, _| window.refresh());
            let seen: Option<i64> = flags::get(store.profile(), SEEN);
            let told = seen == Some(two[1].at);
            cx.debug_bounds("notice-action")
                .filter(|_| told)
                .map(|_| ())
        });
        let see = cx.debug_bounds("notice-action").unwrap().center();
        cx.simulate_click(see, Modifiers::default());
        until(cx, "the history", |cx| {
            cx.debug_bounds("history-changes").map(|_| ())
        });

        // Nothing is said twice.
        cx.executor().advance_clock(EVERY * 2);
        cx.run_until_parked();
        assert!(cx.debug_bounds("notice-action").is_none());
        drop(shell);
    }
}
