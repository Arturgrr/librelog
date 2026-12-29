use std::collections::HashSet;

use futures::StreamExt as _;

use super::*;
use crate::{
    assistant::{
        scope::{LOCKED, OUTSIDE, ScopeNote},
        servers::{Ask, testing::echo},
    },
    meaning::testing::{engine as made_up, put_model},
    store::{self, Settings, Store, create_note, folders, read_note, rename_note, set_setting},
};

struct Library {
    db: Arc<Db>,
    files: Arc<FsSyncCore>,
    /// The person says this to every question.
    says: bool,
}

impl Library {
    async fn note(&self, title: &str, text: &str) -> String {
        let note = create_note(&self.db, "").await.unwrap();
        rename_note(&self.db, &note, title).await.unwrap();
        let body = anlg_tiptap::md_to_tiptap_json(text).unwrap().to_string();
        let page = store::memo_page(&self.db, &note).await.unwrap();
        sqlx::query("UPDATE session_documents SET body = ? WHERE id = ?")
            .bind(body)
            .bind(page)
            .execute(self.db.pool())
            .await
            .unwrap();
        note
    }

    async fn mark(&self, note: &str, what: &str) {
        let query = format!("UPDATE sessions SET {what} = 1 WHERE id = ?");
        sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(note)
            .execute(self.db.pool())
            .await
            .unwrap();
    }

    async fn toolbox(&self, scope: Option<&QuestionScope>, opened: &[&str]) -> Toolbox {
        let (desk, mut asked) = mpsc::unbounded::<Asked>();
        let says = self.says;
        tokio::spawn(async move {
            while let Some((question, reply)) = asked.next().await {
                let busy = matches!(question, Question::IsBusy(_));
                let _ = reply.send(says && !busy);
            }
        });
        let opened: HashSet<_> = opened.iter().map(|note| (*note).to_owned()).collect();
        Toolbox {
            db: self.db.clone(),
            files: self.files.clone(),
            reach: Reach::load(&self.db, scope, &opened).await.unwrap(),
            current: None,
            folders: Vec::new(),
            summary: None,
            started_at: chrono::Utc::now().timestamp_millis(),
            desk,
            meaning: None,
            servers: Servers::new(tokio::runtime::Handle::current()),
            offered: Vec::new(),
        }
    }
}

async fn run(toolbox: &Toolbox, name: &str, input: Value) -> Outcome {
    let call = ToolCall {
        id: format!("{name}-call"),
        name: name.into(),
        input,
        kept: Value::Null,
    };
    toolbox.run(&call).await
}

fn with<F: Future<Output = ()>>(says: bool, work: impl FnOnce(Library) -> F) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let files = store.files();
    store.block_on(|db| async move { work(Library { db, files, says }).await });
}

/// Every tool that reads a note by its id, with what it needs for one.
fn readers(note: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("get_meeting", json!({"meeting_id": note})),
        ("get_meeting_transcript", json!({"meeting_id": note})),
        ("get_recurring_meeting_history", json!({"meeting_id": note})),
        ("find_related_meetings", json!({"meeting_id": note})),
        (
            "search_meeting_content",
            json!({"query": "zebra", "meeting_ids": [note]}),
        ),
        ("search_meetings", json!({"query": "zebra"})),
        ("search_meetings", json!({})),
        ("list_meetings", json!({})),
        ("review_meetings", json!({"meeting_ids": [note]})),
        ("edit_memo", json!({"sessionId": note, "content": "mine"})),
        (
            "edit_summary",
            json!({"sessionId": note, "content": "mine"}),
        ),
        (
            "apply_session_correction",
            json!({"sessionId": note, "oldText": "zebra", "newText": "horse"}),
        ),
        (
            "rename_meeting",
            json!({"meeting_id": note, "title": "Mine"}),
        ),
        (
            "move_meetings_to_folder",
            json!({"meeting_ids": [note], "folder_path": ""}),
        ),
        (
            "move_meeting_contents",
            json!({"sourceMeetingId": note, "targetMeetingId": "other"}),
        ),
    ]
}

#[test]
fn a_locked_note_is_never_read_listed_or_changed() {
    with(true, |library| async move {
        let note = library.note("Secret plan", "The zebra is hidden").await;
        library.mark(&note, "locked").await;
        let toolbox = library.toolbox(None, &[]).await;
        for (tool, input) in readers(&note) {
            let said = match run(&toolbox, tool, input).await {
                Ok(output) => output.to_string(),
                Err(reason) => reason,
            };
            assert!(
                !said.contains("hidden") && !said.contains("Secret"),
                "{tool}: {said}"
            );
        }
        let untouched = read_note(&library.db, &note).await.unwrap().unwrap();
        assert_eq!(untouched.title, "Secret plan");
        assert_eq!(untouched.markdown, "The zebra is hidden");
        let refused = run(&toolbox, "get_meeting", json!({"meeting_id": note})).await;
        assert_eq!(refused, Err(LOCKED.to_owned()));

        // The person opened it, so it is like any other.
        let toolbox = library.toolbox(None, &[&note]).await;
        let read = run(&toolbox, "get_meeting", json!({"meeting_id": note})).await;
        assert!(read.unwrap().to_string().contains("hidden"));
    });
}

#[test]
fn a_private_note_is_not_found_by_any_search() {
    with(true, |library| async move {
        let note = library.note("Doctor", "The zebra is private").await;
        library.mark(&note, "sensitive").await;
        let toolbox = library.toolbox(None, &[]).await;
        for (tool, input) in readers(&note).into_iter().take(9) {
            let said = match run(&toolbox, tool, input).await {
                Ok(output) => output.to_string(),
                Err(reason) => reason,
            };
            assert!(
                !said.contains("private") && !said.contains("Doctor"),
                "{tool}: {said}"
            );
        }
    });
}

#[test]
fn a_limited_question_stays_within_its_meetings() {
    with(true, |library| async move {
        let inside = library.note("Inside", "zebra one").await;
        let outside = library.note("Outside", "zebra two").await;
        let scope = QuestionScope {
            meetings: vec![ScopeNote {
                id: inside.clone(),
                title: "Inside".into(),
            }],
            ..QuestionScope::default()
        };
        let toolbox = library.toolbox(Some(&scope), &[]).await;
        let names: Vec<_> = definitions(true)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(names.contains(&"get_meeting".to_owned()));
        assert!(!names.contains(&"edit_memo".to_owned()));
        for (tool, input) in readers(&outside) {
            let said = match run(&toolbox, tool, input).await {
                Ok(output) => output.to_string(),
                Err(reason) => reason,
            };
            assert!(
                !said.contains("Outside") && !said.contains("two"),
                "{tool}: {said}"
            );
        }
        let refused = run(&toolbox, "get_meeting", json!({"meeting_id": outside})).await;
        assert_eq!(refused, Err(OUTSIDE.to_owned()));
        let found = run(&toolbox, "search_meetings", json!({"query": "zebra"}))
            .await
            .unwrap();
        assert_eq!(found["results"].as_array().unwrap().len(), 1);
        assert_eq!(found["results"][0]["id"], json!(inside));
    });
}

#[test]
fn a_search_ranks_whole_phrases_first_in_any_case_and_with_accents() {
    with(true, |library| async move {
        let phrase = library
            .note("Um", "Falamos da AÇÃO judicial de maio.")
            .await;
        let word = library.note("Dois", "Uma ação qualquer.").await;
        library.note("Três", "Nada.").await;
        let toolbox = library.toolbox(None, &[]).await;
        let input = json!({"query": "ação judicial"});
        let found = run(&toolbox, "search_meeting_content", input)
            .await
            .unwrap();
        let ids: Vec<_> = found["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|it| it["meeting_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, [&*phrase, &*word]);
        assert_eq!(found["scanned"], 3);
        let snippet = &found["results"][0]["snippets"][0];
        assert_eq!(snippet["text"], "Falamos da AÇÃO judicial de maio.");
    });
}

#[test]
fn a_text_changes_only_when_the_person_says_yes() {
    for says in [false, true] {
        with(says, |library| async move {
            let note = library.note("Note", "Before").await;
            let toolbox = library.toolbox(None, &[]).await;
            let input = json!({"sessionId": note, "content": "After"});
            let output = run(&toolbox, "edit_memo", input).await.unwrap();
            assert_eq!(output["status"], if says { "applied" } else { "declined" });
            let text = read_note(&library.db, &note)
                .await
                .unwrap()
                .unwrap()
                .markdown;
            assert_eq!(text, if says { "After" } else { "Before" });

            let change = |key: &str, value: Value| {
                run(
                    &toolbox,
                    "change_setting",
                    json!({"key": key, "value": value}),
                )
            };
            let output = change("theme", json!("dark")).await.unwrap();
            assert_eq!(output["status"], if says { "applied" } else { "declined" });
            let theme = Settings::load(&library.db).await.unwrap().text("theme");
            assert_eq!(theme == "dark", says);
            let output = change("theme", json!("pink")).await.unwrap();
            assert_eq!(output["status"], "error");
            let output = change("profile_about_me", json!("x")).await.unwrap();
            assert_eq!(output["status"], "error");
        });
    }
}

#[test]
fn a_correction_reaches_the_title_the_words_and_the_dictionary() {
    with(true, |library| async move {
        let note = library.note("Call with Jon", "").await;
        let words = json!([
            {"id": "a", "text": "Hello", "start_ms": 0, "end_ms": 100, "channel": 0},
            {"id": "b", "text": "Jon,", "start_ms": 100, "end_ms": 300, "channel": 0},
        ]);
        sqlx::query(
            "INSERT INTO transcripts (id, session_id, started_at_ms, words_json, memo)
             VALUES ('t', ?, 0, ?, '')",
        )
        .bind(&note)
        .bind(words.to_string())
        .execute(library.db.pool())
        .await
        .unwrap();
        let toolbox = library.toolbox(None, &[]).await;
        let input = json!({
            "sessionId": note, "oldText": "Jon", "newText": "Joaquim Silva",
            "dictionaryTerms": ["Joaquim Silva"],
        });
        let output = run(&toolbox, "apply_session_correction", input)
            .await
            .unwrap();
        assert_eq!(output["status"], "applied", "{output}");
        assert_eq!(
            output["titleChange"]["nextTitle"],
            "Call with Joaquim Silva"
        );
        assert_eq!(
            output["dictionaryChanges"]["addedTerms"],
            json!(["Joaquim Silva"])
        );
        let said = store::transcript_texts(&library.db, &note).await.unwrap();
        let said: Value = serde_json::from_str(&said[0].words_json).unwrap();
        assert_eq!(said[1]["text"], "Joaquim");
        assert_eq!(
            (&said[1]["end_ms"], &said[2]["start_ms"]),
            (&json!(200), &json!(200))
        );
        assert_eq!(said[2]["id"], "b:correction:1");
    });
}

#[test]
fn meetings_move_to_a_folder_that_exists() {
    with(true, |library| async move {
        let note = library.note("Note", "").await;
        let toolbox = library.toolbox(None, &[]).await;
        let to = |folder: &str| json!({"meeting_ids": [note, note, "gone"], "folder_path": folder});
        let nowhere = run(&toolbox, "move_meetings_to_folder", to("Work"))
            .await
            .unwrap();
        assert_eq!(nowhere["status"], "error");
        run(
            &toolbox,
            "create_folder",
            json!({"folder_path": "Work/Launch"}),
        )
        .await
        .unwrap();
        let moved = run(&toolbox, "move_meetings_to_folder", to("Work/Launch"))
            .await
            .unwrap();
        assert_eq!(
            (&moved["status"], &moved["moved"]),
            (&json!("partial"), &json!(1))
        );
        let results = for_the_model("move_meetings_to_folder", &moved)["results"].clone();
        assert_eq!(results.as_array().unwrap().len(), 1);
        let folders = run(&toolbox, "list_folders", json!({"query": "launch"}))
            .await
            .unwrap();
        assert_eq!(folders["folders"], json!(["Work/Launch"]));
        assert_eq!(folders::parent("Work/Launch"), "Work");
    });
}

#[test]
fn a_search_by_meaning_never_tells_a_locked_or_private_note() {
    with(true, |library| async move {
        let toolbox = library.toolbox(None, &[]).await;
        let input = json!({"query": "money"});
        let off = run(&toolbox, "semantic_search", input.clone())
            .await
            .unwrap();
        assert_eq!(off["status"], "unavailable");

        let seen = library.note("Budget", "Ten").await;
        let locked = library.note("Budget of the house", "Twenty").await;
        library.mark(&locked, "locked").await;
        let private = library.note("Dinheiro", "Thirty").await;
        library.mark(&private, "sensitive").await;
        let profile = tempfile::tempdir().unwrap();
        put_model(profile.path());
        let index = made_up("", "").index(library.db.clone(), profile.path());
        store::set_setting(&library.db, "semantic_search", true.into())
            .await
            .unwrap();
        let runs = index.clone();
        let runs = tokio::spawn(async move { runs.run().await });
        while index.status().await.unwrap().index.indexed_meetings < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        runs.abort();
        let toolbox = Toolbox {
            meaning: Some(index),
            ..library.toolbox(None, &[]).await
        };
        let found = run(&toolbox, "semantic_search", input).await.unwrap();
        assert_eq!(found["status"], "ok");
        let results = found["results"].as_array().unwrap();
        assert_eq!(results.len(), 1, "{found}");
        assert_eq!(results[0]["meeting_id"], json!(seen));
        assert!(!found.to_string().contains("Twenty"));
    });
}

#[cfg(unix)]
#[test]
fn the_tools_of_a_server_ask_first_and_never_get_private_data() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("asked");
    let said = || std::fs::read_to_string(&log).unwrap_or_default();
    for says in [false, true] {
        let server = echo("linear", &log);
        let log = &said;
        with(says, async move |library| {
            let store_list = |servers: Value| {
                let db = library.db.clone();
                async move {
                    let servers = servers.to_string().into();
                    set_setting(&db, "chat_mcp_servers", servers).await.unwrap();
                    Settings::load(&db).await.unwrap()
                }
            };
            let kinds = r#"["emails"]"#.into();
            set_setting(&library.db, "privacy_redact_kinds", kinds)
                .await
                .unwrap();
            let mut toolbox = library.toolbox(None, &[]).await;
            let settings = store_list(json!([server])).await;
            toolbox.offered = toolbox.servers.offered(&settings).await;
            let names: Vec<_> = toolbox
                .definitions()
                .into_iter()
                .map(|it| it.name)
                .collect();
            let (read, write) = ("mcp__Linear_Tools__read", "mcp__Linear_Tools__write");
            assert!(names.ends_with(&[read.to_owned(), write.to_owned()]));

            // One that only reads doesn't ask, and no address leaves.
            let input = || json!({"text": "of ana@example.com"});
            let answer = run(&toolbox, read, input()).await.unwrap();
            assert_eq!(answer["content"][0]["text"], "echo: of ana@example.com");
            assert!(log().contains("[EMAIL 1]") && !log().contains("ana@example.com"));

            let before = log();
            let answer = run(&toolbox, write, input()).await.unwrap();
            if says {
                assert_eq!(answer["content"][0]["text"], "echo: of ana@example.com");
            } else {
                assert_eq!(answer["status"], "declined");
                assert_eq!(log(), before);
            }

            let mut server = server;
            server.ask = Ask::Always;
            server.disabled = vec!["write".into()];
            let mut off = server.clone();
            (off.id, off.name, off.enabled) = ("off".into(), "Off".into(), false);
            let settings = store_list(json!([server, off])).await;
            toolbox.offered = toolbox.servers.offered(&settings).await;
            assert_eq!(toolbox.offered.len(), 1);
            let answer = run(&toolbox, read, input()).await.unwrap();
            assert_eq!(answer["status"] == "declined", !says);

            // What to hide can't be read: nothing is sent.
            let kinds = "junk".into();
            set_setting(&library.db, "privacy_redact_kinds", kinds)
                .await
                .unwrap();
            let before = log();
            if says {
                run(&toolbox, read, input()).await.unwrap_err();
            }
            assert_eq!(log(), before);
            toolbox.servers.disconnect_all().await;
        });
    }
}
