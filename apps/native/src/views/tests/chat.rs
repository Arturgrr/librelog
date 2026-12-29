use std::sync::Mutex;

use gpui::VisualContext as _;
use serde_json::json;

use super::*;
use crate::{
    assistant::{QuestionScope, Role, SavedPrompt, Topic, assistant, servers::testing::echo},
    views::chat::Mode,
};

const TOGGLE: &str = if cfg!(target_os = "macos") {
    "cmd-j"
} else {
    "ctrl-j"
};
/// What the provider says next, and all that it was asked.
#[derive(Clone)]
struct Provider {
    next: Arc<Mutex<Answer>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Provider {
    /// `Call` is answered once: what follows the use of the tool is "Done.".
    fn begin(cx: &mut VisualTestContext, store: &Store, first: Answer) -> Self {
        let this = Self {
            next: Arc::new(Mutex::new(first)),
            asked: Arc::default(),
        };
        let given = this.clone();
        let address = serve_model(move |question| {
            if question.contains("Write a concise chat title") {
                return Answer::Write("About the launch".into());
            }
            given.asked.lock().unwrap().push(question.to_owned());
            let mut next = given.next.lock().unwrap();
            let answer = next.clone();
            if matches!(answer, Answer::Call(..)) {
                *next = Answer::Write("Done.".into());
            }
            answer
        });
        choose_model(store, &address.unwrap());
        wait_for_settings(cx, "the model", store::has_assistant_model);
        this
    }

    fn says(&self, answer: Answer) {
        *self.next.lock().unwrap() = answer;
    }

    fn last_asked(&self) -> String {
        self.asked.lock().unwrap().last().unwrap().clone()
    }
}

fn wait_for_settings(
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&store::Settings) -> bool,
) {
    until(cx, what, |cx| {
        cx.update(|_, cx| check(&preferences::preferences(cx).read(cx).settings()).then_some(()))
    });
}

fn ask(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.simulate_keystrokes("enter");
}

fn wait_for_answer(cx: &mut VisualTestContext, text: &str) {
    until(cx, text, |cx| {
        cx.update(|_, cx| {
            let assistant = assistant(cx);
            let talk = assistant.read(cx).talk(Topic::General);
            let last = talk.messages.last()?;
            let said = last.role == Role::Assistant && last.text().contains(text);
            (said && !talk.is_busy()).then_some(())
        })
    });
}

fn mode(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Mode {
    shell.read_with(cx, |shell, cx| shell.chat().read(cx).mode())
}

#[gpui::test]
fn the_chat_opens_moves_and_closes(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    cx.simulate_keystrokes(TOGGLE);
    until(cx, "what to set up", |cx| cx.debug_bounds("chat-set-up"));
    Provider::begin(cx, &store, Answer::Write("Yes.".into()));
    until(cx, "the suggestions", |cx| cx.debug_bounds("suggestion-0"));
    click(cx, "chat-panel");
    assert_eq!(mode(&shell, cx), Mode::Panel);
    // The keyboard stays with the question.
    ask(cx, "Is it ready?");
    wait_for_answer(cx, "Yes.");
    click(cx, "chat-float");
    assert_eq!(mode(&shell, cx), Mode::Floating);
    cx.simulate_keystrokes("escape");
    assert_eq!(mode(&shell, cx), Mode::Closed);
    cx.simulate_keystrokes(TOGGLE);
    until(cx, "the answer again", |cx| cx.debug_bounds("chat-text"));
    cx.simulate_keystrokes(TOGGLE);
    assert_eq!(mode(&shell, cx), Mode::Closed);
}

#[gpui::test]
fn a_source_opens_its_note_and_the_open_note_goes_with_the_question(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let first = write_note(cx, &store, &shell, "Kickoff", "the first budget");
    let second = write_note(cx, &store, &shell, "Review", "the second budget");
    until(cx, "both to be saved", |_| {
        let saved = body(&store, &first).body.contains("first")
            && body(&store, &second).body.contains("second");
        saved.then_some(())
    });
    let provider = Provider::begin(cx, &store, Answer::Write(format!("[m:{first}] says so.")));
    click(cx, "chat-open");
    ask(cx, "What is the budget?");
    wait_for_answer(cx, "says so.");
    let asked = provider.last_asked();
    assert!(asked.contains("the second budget"), "{asked}");
    let text = until(cx, "the answer", |cx| cx.debug_bounds("chat-text"));
    cx.simulate_click(
        point(text.left() + px(3.), text.top() + px(10.)),
        Modifiers::default(),
    );
    until(cx, "the source", |cx| {
        let open = shell.read_with(cx, |shell, cx| {
            shell.open_view().map(|note| note.read(cx).id().to_owned())
        });
        (open.as_deref() == Some(&*first)).then_some(())
    });
}

#[gpui::test]
fn an_edit_is_applied_only_when_agreed_and_keeps_what_was_typed(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Kickoff", "Budget");
    until(cx, "the first save", |_| {
        body(&store, &note).body.contains("Budget").then_some(())
    });
    let edit = |text: &str| Answer::Call("edit_memo", json!({ "content": text }));
    let provider = Provider::begin(cx, &store, edit("Budget\n\nFrom the assistant"));
    click(cx, "chat-open");
    ask(cx, "Say who wrote it");
    until(cx, "the question", |cx| cx.debug_bounds("chat-decline"));
    assert!(!body(&store, &note).body.contains("From the assistant"));
    click(cx, "chat-decline");
    wait_for_answer(cx, "Done.");
    assert!(!body(&store, &note).body.contains("From the assistant"));

    provider.says(edit("Budget\n\nFrom the assistant"));
    ask(cx, "Say it again");
    until(cx, "the question", |cx| cx.debug_bounds("chat-agree"));
    let open = shell.read_with(cx, |shell, _| shell.open_view().unwrap());
    cx.focus(&open);
    cx.simulate_input(" typed meanwhile");
    // Before the pause that saves.
    click(cx, "chat-agree");
    wait_for_answer(cx, "Done.");
    let saved = body(&store, &note).body;
    assert!(saved.contains("typed meanwhile"), "{saved}");
    until(cx, "the note on screen", |cx| {
        let shown = shell.read_with(cx, |shell, cx| shell.open_text(cx))?;
        shown.contains("typed meanwhile").then_some(())
    });
}

#[cfg(unix)]
#[gpui::test]
fn a_tool_of_a_server_runs_only_when_agreed(cx: &mut TestAppContext) {
    let (folder, store, _shell, cx) = open(cx);
    let log = folder.path().join("asked");
    let calls = || {
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        said.matches("tools/call").count()
    };
    let servers = json!([echo("linear", &log)]).to_string();
    store
        .block_on(
            |db| async move { store::set_setting(&db, "chat_mcp_servers", servers.into()).await },
        )
        .unwrap();
    let create = || Answer::Call("mcp__Linear_Tools__write", json!({ "text": "Launch" }));
    let provider = Provider::begin(cx, &store, create());
    cx.simulate_keystrokes(TOGGLE);
    until(cx, "the chat", |cx| cx.debug_bounds("chat-panel"));
    ask(cx, "Create an issue");
    until(cx, "the question", |cx| cx.debug_bounds("chat-decline"));
    assert_eq!(calls(), 0);
    click(cx, "chat-decline");
    wait_for_answer(cx, "Done.");
    assert_eq!(calls(), 0);
    assert!(
        provider
            .last_asked()
            .contains("The user declined this call")
    );

    provider.says(create());
    ask(cx, "Create it now");
    until(cx, "the question", |cx| cx.debug_bounds("chat-agree"));
    click(cx, "chat-agree");
    wait_for_answer(cx, "Done.");
    assert_eq!(calls(), 1);
    assert!(provider.last_asked().contains("echo: Launch"));
    until(cx, "the call in the answer", |cx| {
        cx.debug_bounds("chat-server-tool")
    });
}

#[gpui::test]
fn a_summary_that_the_chat_changed_can_go_back(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let next = Arc::new(Mutex::new(Answer::Write(SUMMARY.into())));
    let given = next.clone();
    let address = serve_model(move |question| {
        if is_about_tasks(question) {
            return Answer::Write(r#"{"items":[]}"#.into());
        }
        if question.contains("Write a concise chat title") {
            return Answer::Write("Launch".into());
        }
        let mut next = given.lock().unwrap();
        std::mem::replace(&mut *next, Answer::Write("Done.".into()))
    });
    choose_model(&store, &address.unwrap());
    let note = write_note(cx, &store, &shell, "First", "budget");
    hear(cx, &store, &note, MEETING);
    until(cx, "the summary", |_| {
        let done = summary_of(&store, &note).contains("Ana sends the final text.");
        done.then_some(())
    });
    click(cx, "page-summary");
    *next.lock().unwrap() = Answer::Call(
        "edit_summary",
        json!({ "content": "# Launch\n\n- Shorter now." }),
    );
    click(cx, "chat-open");
    ask(cx, "Make it shorter");
    until(cx, "the change", |_| {
        let changed = summary_of(&store, &note).contains("Shorter now.");
        changed.then_some(())
    });
    until(cx, "the way back", |cx| cx.debug_bounds("summary-changed"));
    cx.simulate_keystrokes(TOGGLE);
    click(cx, "summary-undo-edit");
    until(cx, "the old summary", |_| {
        let back = summary_of(&store, &note).contains("Ana sends the final text.");
        back.then_some(())
    });
    until(cx, "the banner to leave", |cx| {
        cx.debug_bounds("summary-changed").is_none().then_some(())
    });
}

#[gpui::test]
fn an_answer_stops_fails_and_is_tried_again(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let provider = Provider::begin(cx, &store, Answer::Begin("It is".into()));
    cx.simulate_keystrokes(TOGGLE);
    ask(cx, "When?");
    until(cx, "some text", |cx| cx.debug_bounds("chat-text"));
    click(cx, "chat-stop");
    until(cx, "it to stop", |cx| {
        cx.debug_bounds("chat-stop").is_none().then_some(())
    });
    provider.says(Answer::Refuse(401));
    ask(cx, "And now?");
    until(cx, "the failure", |cx| cx.debug_bounds("chat-error"));
    provider.says(Answer::Write("In May.".into()));
    click(cx, "chat-retry");
    wait_for_answer(cx, "In May.");
    provider.says(Answer::Write("In June.".into()));
    click(cx, "chat-regenerate");
    wait_for_answer(cx, "In June.");
}

#[gpui::test]
fn an_older_chat_comes_back_and_is_put_away(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    Provider::begin(cx, &store, Answer::Write("In May.".into()));
    cx.simulate_keystrokes(TOGGLE);
    until(cx, "the suggestions", |cx| cx.debug_bounds("suggestion-0"));
    ask(cx, "When?");
    wait_for_answer(cx, "In May.");
    until(cx, "its title", |cx| {
        cx.update(|_, cx| {
            let assistant = assistant(cx);
            let chats = &assistant.read(cx).chats(Topic::General).recent;
            (chats.first()?.title == "About the launch").then_some(())
        })
    });
    click(cx, "chat-new");
    until(cx, "an empty chat", |cx| cx.debug_bounds("suggestion-0"));
    click(cx, "chat-history");
    click(cx, "chat-row");
    wait_for_answer(cx, "In May.");
}

#[gpui::test]
fn notes_are_named_and_prompts_chosen_while_writing(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Kickoff", "the budget is ten");
    write_note(cx, &store, &shell, "Other", "nothing");
    until(cx, "the save", |_| {
        body(&store, &note).body.contains("ten").then_some(())
    });
    let provider = Provider::begin(cx, &store, Answer::Write("Ten.".into()));
    let prompts = json!([{ "id": "1", "name": "money", "text": "How much money?" }]).to_string();
    store.block_on(|db| async move {
        store::set_setting(&db, "chat_saved_prompts", prompts.into())
            .await
            .unwrap();
    });
    wait_for_settings(cx, "the prompts", |settings| {
        !SavedPrompt::all(settings).is_empty()
    });
    click(cx, "chat-open");
    cx.simulate_input("Read @Kick");
    until(cx, "the note", |cx| cx.debug_bounds("chat-offer-0"));
    cx.simulate_keystrokes("enter");
    ask(cx, "please");
    wait_for_answer(cx, "Ten.");
    let asked = provider.last_asked();
    assert!(asked.contains("the budget is ten"), "{asked}");

    cx.simulate_input("/mon");
    until(cx, "the prompt", |cx| cx.debug_bounds("chat-offer-0"));
    cx.simulate_keystrokes("enter enter");
    until(cx, "the question", |_| {
        provider
            .last_asked()
            .contains("How much money?")
            .then_some(())
    });
}

#[gpui::test]
fn a_question_is_limited_to_a_folder(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    make_folders(&store, &["Work"]);
    Provider::begin(cx, &store, Answer::Write("Nothing.".into()));
    click(cx, "folder-Work");
    click(cx, "folder-ask");
    until(cx, "the limit", |cx| cx.debug_bounds("scope-remove-0"));
    let scope =
        |cx: &mut VisualTestContext| cx.update(|_, cx| assistant(cx).read(cx).scope.clone());
    assert_eq!(scope(cx).folders, ["Work"]);
    click(cx, "scope-remove-0");
    until(cx, "no limit", |cx| {
        (scope(cx) == QuestionScope::default()).then_some(())
    });
}
