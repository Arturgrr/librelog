use std::sync::Mutex;

use anlg_automation_runtime::{AutomationRunStatus, AutomationTrigger, ScheduleFrequency};
use serde_json::json;

use super::*;
use crate::{
    assistant::{Topic, assistant},
    automations::{automations, knowledge::topics},
    store::{Action, Conditions, Period, Step, Trigger, Workflow, save_workflow, workflows},
};

fn list(store: &Store) -> Vec<Workflow> {
    let settings = store.block_on(|db| async move { store::Settings::load(&db).await });
    workflows(&settings.unwrap())
}

fn settings(store: &Store) -> store::Settings {
    store
        .block_on(|db| async move { store::Settings::load(&db).await })
        .unwrap()
}

fn put(store: &Store, workflow: Workflow) {
    store
        .block_on(|db| async move { save_workflow(&db, workflow).await })
        .unwrap();
}

fn made(trigger: Trigger, steps: Vec<Action>) -> Workflow {
    Workflow {
        enabled: true,
        trigger,
        steps: steps.into_iter().map(Step::new).collect(),
        ..Workflow::new("Mine")
    }
}

fn ran(cx: &mut VisualTestContext, store: &Store) -> anlg_automation_runtime::AutomationRunRecord {
    until(cx, "the run", |_| list(store)[0].last_run.clone())
}

fn answers(tell: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> String {
    let address = serve_model(move |question| {
        let told = tell(question);
        Answer::Write(told.unwrap_or_else(|| {
            if is_about_tasks(question) {
                r#"{"items":[]}"#.into()
            } else {
                SUMMARY.into()
            }
        }))
    });
    address.unwrap()
}

#[gpui::test]
fn an_automation_is_made_step_by_step_turned_on_and_deleted(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    make_folders(&store, &["Done"]);
    // It moves what is under it.
    until(cx, "the folder", |cx| cx.debug_bounds("folder-Done"));
    click(cx, "nav-automations");
    click(cx, "automations-add");
    until(cx, "the page", |cx| cx.debug_bounds("workflow-page"));
    assert_eq!(list(&store)[0].title, "Untitled automation");
    click(cx, "add-step");
    // An export, a folder, and nothing that needs another trigger.
    cx.simulate_keystrokes("down down enter");
    until(cx, "the step", |_| {
        matches!(
            list(&store)[0].steps.first()?.action,
            Action::MoveToFolder { .. }
        )
        .then_some(())
    });
    // It can't be turned on before it knows the folder.
    click(cx, "automation-enable");
    cx.run_until_parked();
    assert!(!list(&store)[0].enabled);
    click(cx, "select-folder-0");
    cx.simulate_keystrokes("down enter");
    until(cx, "the folder", |_| {
        list(&store)[0].steps[0].action.is_ready().then_some(())
    });
    click(cx, "automation-enable");
    until(cx, "it on", |_| list(&store)[0].enabled.then_some(()));

    // With this trigger the step has no place, so it is off again.
    click(cx, "select-trigger");
    cx.simulate_keystrokes("up enter");
    until(cx, "the schedule", |_| {
        let list = list(&store);
        (list[0].trigger == Trigger::Schedule && !list[0].enabled).then_some(())
    });
    click(cx, "remove-step-0");
    until(cx, "no steps", |_| {
        list(&store)[0].steps.is_empty().then_some(())
    });
    click(cx, "automation-menu");
    cx.simulate_keystrokes("down enter");
    until(cx, "it gone", |_| list(&store).is_empty().then_some(()));
    until(cx, "the overview", |cx| cx.debug_bounds("agent-profile"));
}

#[gpui::test]
fn a_meeting_that_ends_is_exported_moved_and_not_a_second_time(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    make_folders(&store, &["Done"]);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let address = answers(move |question| {
        seen.lock().unwrap().push(question.to_owned());
        None
    });
    choose_model(&store, &address);
    let template = store.block_on(|db| async move {
        store::create_template(
            &db,
            &store::TemplateText {
                title: "Short".into(),
                description: "Only the decisions, please".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
    });
    let files = folder.path().join("exports");
    std::fs::create_dir_all(&files).unwrap();
    put(
        &store,
        made(
            Trigger::MeetingCompleted,
            vec![
                Action::MarkdownExport {
                    directory: files.to_str().unwrap().into(),
                    options: None,
                },
                Action::SummaryTemplate {
                    template_id: template,
                },
                Action::MoveToFolder {
                    folder_path: "Done".into(),
                },
            ],
        ),
    );
    let note = write_note(cx, &store, &shell, "Launch", "budget");
    let ends = |cx: &mut VisualTestContext| {
        let note = note.clone();
        cx.update(|_, cx| {
            automations(cx).update(cx, |it, cx| {
                it.trigger(AutomationTrigger::MeetingCompleted, note, cx);
            });
        });
    };
    hear(cx, &store, &note, MEETING);
    until(cx, "the words", |_| {
        said(&store, &note).contains("January").then_some(())
    });
    ends(cx);
    let run = ran(cx, &store);
    assert_eq!(run.status, AutomationRunStatus::Success, "{}", run.detail);
    assert!(run.detail.contains("moved to Done"), "{}", run.detail);
    assert_eq!(notes(&store)[0].folders, ["Done"]);
    let written = std::fs::read_dir(&files).unwrap().next().unwrap().unwrap();
    let written = std::fs::read_to_string(written.path()).unwrap();
    assert!(written.contains("fifteenth of January"), "{written}");
    until(cx, "the summary", |_| {
        (!summary_of(&store, &note).is_empty()).then_some(())
    });
    let asked = asked.lock().unwrap().join("\n");
    assert!(asked.contains("Only the decisions, please"), "{asked}");
    assert_eq!(list(&store)[0].processed, std::slice::from_ref(&note));

    let of = note.clone();
    store.block_on(|db| async move { store::move_note(&db, &of, "").await.unwrap() });
    ends(cx);
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(notes(&store)[0].folders.is_empty());
}

#[gpui::test]
fn an_automation_for_a_folder_follows_it_and_answers_when_a_note_goes_in(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    make_folders(&store, &["Clients", "Clients/Acme"]);
    let files = folder.path().join("exports");
    std::fs::create_dir_all(&files).unwrap();
    let export = Action::MarkdownExport {
        directory: files.to_str().unwrap().into(),
        options: None,
    };
    put(
        &store,
        Workflow {
            tag: "Clients".into(),
            ..made(Trigger::Tagged, vec![export])
        },
    );
    let app_files = store.files();
    store.block_on(|db| async move {
        store::move_folder(&db, &app_files, "Clients", "Customers", false)
            .await
            .unwrap()
    });
    until(cx, "the new name", |_| {
        (list(&store)[0].tag == "Customers").then_some(())
    });
    let note = write_note(cx, &store, &shell, "Launch", "budget");
    hear(cx, &store, &note, MEETING);
    until(cx, "the words", |_| {
        said(&store, &note).contains("January").then_some(())
    });
    assert!(list(&store)[0].last_run.is_none());
    store.block_on(|db| async move {
        store::add_note_folder(&db, &note, "Customers/Acme")
            .await
            .unwrap()
    });
    assert_eq!(ran(cx, &store).status, AutomationRunStatus::Success);
    assert_eq!(std::fs::read_dir(&files).unwrap().count(), 1);
}

#[gpui::test]
fn a_digest_is_written_at_its_time_without_what_is_private(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    make_folders(&store, &["Digests"]);
    let asked = Arc::new(Mutex::new(String::new()));
    let seen = asked.clone();
    let address = answers(move |question| {
        question.contains("weekly recap").then(|| {
            *seen.lock().unwrap() = question.into();
            "**Highlights**\n\n- The launch moved.".into()
        })
    });
    choose_model(&store, &address);
    let open_one = write_note(cx, &store, &shell, "Launch", "budget");
    hear(cx, &store, &open_one, MEETING);
    until(cx, "the summary", |_| {
        (!summary_of(&store, &open_one).is_empty()).then_some(())
    });
    let private = write_note(cx, &store, &shell, "Salaries", "secret raise");
    until(cx, "the text", |_| {
        body(&store, &private).body.contains("secret").then_some(())
    });
    store.block_on(|db| async move {
        sqlx::query("UPDATE sessions SET sensitive = 1 WHERE id = ?")
            .bind(private)
            .execute(db.pool())
            .await
            .unwrap()
    });
    let mut weekly = made(
        Trigger::Schedule,
        vec![Action::MeetingDigest {
            period: Period::Week,
            folder_path: "Digests".into(),
        }],
    );
    weekly.schedule.frequency = ScheduleFrequency::Daily;
    weekly.schedule.time = chrono::Local::now().format("%H:%M").to_string();
    put(&store, weekly);
    cx.executor().advance_clock(Duration::from_secs(61));
    let run = ran(cx, &store);
    assert_eq!(run.status, AutomationRunStatus::Success, "{}", run.detail);
    let digest = notes(&store)
        .into_iter()
        .find(|note| note.title.starts_with("Weekly recap"))
        .unwrap();
    assert_eq!(digest.folders, ["Digests"]);
    assert!(body(&store, &digest.id).body.contains("The launch moved."));
    let asked = asked.lock().unwrap().clone();
    assert!(asked.contains("Meeting: Launch"), "{asked}");
    assert!(!asked.contains("Salaries") && !asked.contains("raise"));

    // Once at its time, and not a minute later.
    let count = notes(&store).len();
    cx.executor().advance_clock(Duration::from_secs(61));
    until(cx, "a moment", |_| Some(()));
    std::thread::sleep(Duration::from_millis(200));
    until(cx, "a moment", |_| Some(()));
    assert_eq!(notes(&store).len(), count);
}

#[gpui::test]
fn the_profile_and_the_knowledge_come_from_the_meetings(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let asked = Arc::new(Mutex::new(String::new()));
    let seen = asked.clone();
    let address = answers(move |question| {
        if question.contains("You maintain a profile") {
            *seen.lock().unwrap() = question.into();
            return Some("## Priorities\nThe launch".into());
        }
        question.contains("You keep a knowledge base").then(|| {
            json!({ "facts": [
                { "topic": "Launch", "fact": "It moved to January 15.", "meeting": 1,
                  "quote": "the launch moves to the fifteenth of January" },
                { "topic": "Launch", "fact": "It costs a million.", "meeting": 1,
                  "quote": "it will cost one million dollars in total" },
            ] })
            .to_string()
        })
    });
    choose_model(&store, &address);
    let note = write_note(cx, &store, &shell, "Launch", "budget");
    hear(cx, &store, &note, MEETING);
    until(cx, "the summary", |_| {
        (!summary_of(&store, &note).is_empty()).then_some(())
    });
    // All of the page in sight.
    cx.simulate_resize(gpui::size(px(1400.), px(1800.)));
    click(cx, "nav-automations");
    click(cx, "agent-profile");
    cx.simulate_input("I lead the launch");
    click(cx, "update-profile");
    until(cx, "the profile", |_| {
        (settings(&store).text("agent_profile_doc") == "## Priorities\nThe launch").then_some(())
    });
    let asked = asked.lock().unwrap().clone();
    assert!(asked.contains("I lead the launch"), "{asked}");

    click(cx, "update-knowledge");
    let topic = until(cx, "the topic", |_| topics(&settings(&store)).pop());
    assert_eq!(topic.title, "Launch");
    let doubts = |topic: &crate::automations::knowledge::Topic| -> Vec<_> {
        let doubts = topic.facts.iter().filter(|it| it.is_unconfirmed());
        doubts.map(|it| it.text.clone()).collect()
    };
    assert_eq!(doubts(&topic), ["It costs a million."]);
    click(cx, "topic-0");
    click(cx, "fact-0-1");
    until(cx, "the meeting", |cx| {
        shell
            .read_with(cx, |shell, cx| {
                shell.open_view().map(|it| it.read(cx).id() == note)
            })
            .filter(|open| *open)
    });
    click(cx, "nav-automations");
    click(cx, "delete-topic-0");
    until(cx, "no topics", |_| {
        topics(&settings(&store)).is_empty().then_some(())
    });
}

#[gpui::test]
fn a_conversation_stays_with_its_automation(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let address = answers(|question| {
        let about = question.contains("Write a concise chat title");
        Some(if about { "Weekly export" } else { "Try this." }.into())
    });
    choose_model(&store, &address);
    until(cx, "the model", |cx| {
        cx.update(|_, cx| {
            let settings = preferences::preferences(cx).read(cx).settings();
            store::has_assistant_model(&settings).then_some(())
        })
    });
    click(cx, "nav-automations");
    until(cx, "the chat", |cx| cx.debug_bounds("chat"));
    assert!(cx.debug_bounds("chat-history").is_none());
    click(cx, "automations-add");
    until(cx, "the page", |cx| cx.debug_bounds("workflow-page"));
    // The shortcut of the chat goes to the one that is there.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-j"
    } else {
        "ctrl-j"
    });
    cx.simulate_input("What should it do?");
    cx.simulate_keystrokes("enter");
    let chat = until(cx, "the conversation", |_| list(&store)[0].chat.clone());
    let talk = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let assistant = assistant(cx);
            let assistant = assistant.read(cx);
            (
                assistant.talk(Topic::Automations).id.clone(),
                assistant.talk(Topic::General).messages.len(),
            )
        })
    };
    assert_eq!(talk(cx), (chat.clone(), 0));
    click(cx, "automation-markdown-export");
    until(cx, "another conversation", |cx| {
        (talk(cx).0 != chat).then_some(())
    });
    let row = &*Box::leak(format!("automation-{}", list(&store)[0].id).into_boxed_str());
    click(cx, row);
    until(cx, "it back", |cx| (talk(cx).0 == chat).then_some(()));

    let at = center(cx, row);
    right_click(cx, at);
    cx.simulate_keystrokes("up enter");
    until(cx, "it gone", |_| list(&store).is_empty().then_some(()));
    until(cx, "its conversation gone too", |_| {
        let left = store.block_on(|db| async move {
            store::load_chats(&db, Topic::Automations, 5)
                .await
                .unwrap()
                .recent
        });
        left.is_empty().then_some(())
    });
}

#[gpui::test]
fn a_note_type_narrows_an_automation(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    make_folders(&store, &["Done"]);
    choose_model(&store, &answers(|_| None));
    let kind = store
        .block_on(|db| async move { store::create_note_type(&db, "", "Client").await })
        .unwrap();
    let workflow = Workflow {
        conditions: Conditions {
            note_type_id: Some(kind.clone()),
            note_subtype_id: None,
        },
        ..made(
            Trigger::NoteEnhanced,
            vec![Action::MoveToFolder {
                folder_path: "Done".into(),
            }],
        )
    };
    put(&store, workflow);
    let other = write_note(cx, &store, &shell, "Other", "budget");
    hear(cx, &store, &other, MEETING);
    until(cx, "its summary", |_| {
        (!summary_of(&store, &other).is_empty()).then_some(())
    });
    let note = write_note(cx, &store, &shell, "Client", "budget");
    let of = note.clone();
    store
        .block_on(|db| async move { store::set_note_type(&db, &of, &kind, "").await })
        .unwrap();
    hear(cx, &store, &note, MEETING);
    ran(cx, &store);
    let folders = |id: &str| {
        let notes = notes(&store);
        notes.into_iter().find(|it| it.id == id).unwrap().folders
    };
    assert_eq!(folders(&note), ["Done"]);
    assert!(folders(&other).is_empty());
}
