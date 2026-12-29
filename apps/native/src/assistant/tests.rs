use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gpui::TestAppContext;

use super::*;
use crate::{
    audio::testing::{Answer, FakeSound, serve_model},
    models::testing::FakeComputer,
    preferences, recorder,
    store::{EditOf, create_note, load_messages, memo_page, read_note, rename_note, set_setting},
    transcriber,
};

struct Desk<'a> {
    _folder: tempfile::TempDir,
    store: Store,
    cx: &'a mut TestAppContext,
}

impl<'a> Desk<'a> {
    fn open(
        cx: &'a mut TestAppContext,
        answer: impl Fn(&str) -> Answer + Send + Sync + 'static,
    ) -> Self {
        cx.executor().allow_parking();
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let address = serve_model(answer).unwrap();
        store.block_on(|db| async move {
            for (key, value) in [
                ("current_llm_provider", json!("custom")),
                ("current_llm_model", json!("tiny")),
                (
                    "ai_provider:llm:custom",
                    json!({"base_url": address, "api_key": "key"}),
                ),
                ("privacy_redact_kinds", json!("[\"emails\"]")),
            ] {
                set_setting(&db, key, value).await.unwrap();
            }
        });
        cx.update(|cx| {
            cx.set_global(store.clone());
            preferences::install(cx).unwrap();
            cx.set_global(Locks::new(None));
            let keys: Keys = Arc::new(|_| Ok(None));
            models::install(FakeComputer::default().found(), cx).unwrap();
            recorder::install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
            transcriber::install(keys.clone(), cx).unwrap();
            install(keys, cx).unwrap();
        });
        Self {
            _folder: folder,
            store,
            cx,
        }
    }

    fn change<T>(
        &mut self,
        change: impl FnOnce(&mut Assistant, &mut Context<Assistant>) -> T,
    ) -> T {
        self.cx.update(|cx| assistant(cx).update(cx, change))
    }

    fn until(&mut self, what: &str, check: impl Fn(&Talk) -> bool) {
        let start = Instant::now();
        loop {
            self.cx.executor().advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
            if self.change(|it, _| check(it.talk(Topic::General))) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waiting for {what}: {:?}",
                self.change(|it, _| it.talk(Topic::General).error.clone()),
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn ask(&mut self, text: &str) {
        self.change(|it, cx| it.send(Topic::General, text.into(), Vec::new(), cx));
    }

    fn answered(&mut self) -> String {
        self.until("the answer", |talk| {
            talk.status == Status::Ready
                && talk
                    .messages
                    .last()
                    .is_some_and(|it| it.role == Role::Assistant)
        });
        self.change(|it, _| it.talk(Topic::General).messages.last().unwrap().text())
    }

    fn kept(&mut self) -> Vec<Message> {
        let id = self.change(|it, _| it.talk(Topic::General).id.clone());
        // The answer is kept right after it is shown.
        std::thread::sleep(Duration::from_millis(150));
        self.store
            .block_on(|db| async move { load_messages(&db, &id).await.unwrap() })
    }

    fn note(&self, title: &'static str, text: &'static str) -> String {
        self.store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            rename_note(&db, &note, title).await.unwrap();
            let body = anlg_tiptap::md_to_tiptap_json(text).unwrap().to_string();
            sqlx::query("UPDATE session_documents SET body = ? WHERE id = ?")
                .bind(body)
                .bind(memo_page(&db, &note).await.unwrap())
                .execute(db.pool())
                .await
                .unwrap();
            note
        })
    }
}

fn is_title(question: &str) -> bool {
    question.contains("Write a concise chat title")
}

#[gpui::test]
fn a_question_is_answered_kept_and_titled(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx, |question| {
        Answer::Write(if is_title(question) {
            "\"Launch date.\"".into()
        } else {
            "It is in May.".into()
        })
    });
    desk.ask("When is the launch?");
    assert_eq!(desk.answered(), "It is in May.");
    let kept = desk.kept();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].metadata["chatScope"], "general");
    let start = Instant::now();
    loop {
        let chats = desk
            .store
            .block_on(|db| async move { store::load_chats(&db, Topic::General, 5).await })
            .unwrap();
        if chats.recent[0].title == "Launch date" {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{chats:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui::test]
fn what_is_private_never_reaches_the_provider(cx: &mut TestAppContext) {
    let seen = Arc::new(Mutex::new(String::new()));
    let asked = seen.clone();
    let mut desk = Desk::open(cx, move |question| {
        if is_title(question) {
            return Answer::Write("Title".into());
        }
        asked.lock().unwrap().push_str(question);
        // The provider only knows the stand-in, which it repeats.
        let stand_in = question
            .rsplit_once("[EMAIL")
            .and_then(|(_, rest)| rest.split_once(']'))
            .map_or(String::new(), |(number, _)| format!("[EMAIL{number}]"));
        Answer::Write(format!("Write to {stand_in} today"))
    });
    let open = desk.note("Team", "Ask ana@example.com first.");
    let locked = desk.note("Vault", "The code is 9471.");
    let of = locked.clone();
    desk.store.block_on(|db| async move {
        sqlx::query("UPDATE sessions SET locked = 1 WHERE id = ?")
            .bind(of)
            .execute(db.pool())
            .await
            .unwrap();
    });
    let named = [open, locked].map(|session_id| To::Session { session_id }.mentioned());
    desk.change(|it, cx| it.send(Topic::General, "Whom do I ask?".into(), named.into(), cx));
    let answer = desk.answered();
    let seen = seen.lock().unwrap().clone();
    assert!(seen.contains("Team") && seen.contains("Whom do I ask?"));
    assert!(!seen.contains("ana@example.com"), "{seen}");
    assert!(!seen.contains("9471") && !seen.contains("Vault"), "{seen}");
    assert_eq!(answer, "Write to ana@example.com today");
}

#[gpui::test]
fn an_answer_stops_waits_in_line_and_is_written_again(cx: &mut TestAppContext) {
    let next = Arc::new(Mutex::new(Answer::Begin("It will never ".into())));
    let given = next.clone();
    let mut desk = Desk::open(cx, move |question| {
        if is_title(question) {
            Answer::Write("Title".into())
        } else {
            given.lock().unwrap().clone()
        }
    });
    desk.ask("One?");
    desk.until("the start", |talk| talk.status == Status::Streaming);
    desk.ask("Two?");
    desk.change(|it, _| assert_eq!(it.talk(Topic::General).queue.len(), 1));
    *next.lock().unwrap() = Answer::Write("First".into());
    desk.change(|it, cx| it.stop(Topic::General, cx));
    assert_eq!(desk.answered(), "First");
    let texts: Vec<_> = desk.kept().iter().map(Message::text).collect();
    assert_eq!(texts, ["One?", "Two?", "First"]);

    *next.lock().unwrap() = Answer::Refuse(401);
    desk.change(|it, cx| it.regenerate(Topic::General, cx));
    desk.until("the failure", |talk| talk.status == Status::Failed);
    // The answer that was there stays until another one is complete.
    let texts: Vec<_> = desk.kept().iter().map(Message::text).collect();
    assert_eq!(texts, ["One?", "Two?", "First"]);

    *next.lock().unwrap() = Answer::Write("Second".into());
    desk.change(|it, cx| it.regenerate(Topic::General, cx));
    assert_eq!(desk.answered(), "Second");
    let texts: Vec<_> = desk.kept().iter().map(Message::text).collect();
    assert_eq!(texts, ["One?", "Two?", "Second"]);
}

#[gpui::test]
fn an_edit_waits_for_the_person(cx: &mut TestAppContext) {
    let mut desk = Desk::open(cx, |question| {
        if is_title(question) {
            Answer::Write("Title".into())
        } else if question.contains("applied") {
            Answer::Write("Done.".into())
        } else {
            Answer::Call("edit_memo", json!({"content": "# Agenda\n\nBudget"}))
        }
    });
    let note = desk.note("Kickoff", "Before");
    let around = Around {
        note: Some(note.clone()),
        ..Around::default()
    };
    desk.change(|it, cx| it.set_around(around, cx));
    desk.ask("Make an agenda");
    desk.until("the edit", |talk| !talk.approvals.is_empty());
    let read = |desk: &Desk| {
        let note = note.clone();
        desk.store
            .block_on(|db| async move { read_note(&db, &note).await })
            .unwrap()
            .unwrap()
            .markdown
    };
    assert_eq!(read(&desk), "Before");
    let call = desk.change(|it, _| {
        let proposal = it.proposals().next().unwrap();
        assert_eq!((proposal.of, &*proposal.current), (EditOf::Memo, "Before"));
        proposal.call.clone()
    });
    desk.change(|it, cx| it.settle(&call, true, cx));
    assert_eq!(desk.answered(), "Done.");
    assert_eq!(read(&desk), "# Agenda\n\nBudget");
    let kept = desk.kept();
    let tool = kept[1].parts.iter().find_map(ToolPart::read).unwrap();
    assert_eq!(tool.name, "edit_memo");
    assert!(matches!(tool.state, Use::Done(output) if output["status"] == "applied"));
}
