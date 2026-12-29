//! The conversation with the assistant, over the note and beside it.

use std::{path::Path, sync::Mutex, time::Duration};

use gpui::{AppContext as _, Context, HeadlessAppContext, WindowHandle, px, size};
use librelog_native::{
    assistant::{Around, Topic, assistant, servers::testing::echo},
    audio::testing::Answer,
    meaning,
    store::{Store, set_setting},
    ui::theme::Appearance,
    views::{
        ChatView, Shell,
        settings::{Page, open_settings},
    },
};
use serde_json::json;

use super::{capture, click, hover, press, settle};

/// What the model says next, the last one first.
static NEXT: Mutex<Vec<Answer>> = Mutex::new(Vec::new());

const DECIDED: &str = "Vocês fecharam **três pontos** [m:s1@00:01]:\n\n\
    1. O lançamento fica para 15 de janeiro, com um grupo menor na primeira semana [m:s1].\n\
    2. O orçamento do trimestre continua o mesmo.\n\
    3. O time de lançamento aprova o texto final.\n\n\
    | Quem | O quê |\n|---|---|\n| Ana | Manda o texto |\n| Rafa | Escolhe o grupo |\n\n\
    Ficou em aberto quem cuida do `convite`.";
const NOTE: &str = "## Antes da reunião\n\nConfirmar a data com o **time de lançamento** e revisar o cronograma.\n\n\
    - Orçamento do trimestre\n- Quem aprova o texto final: Ana";

/// The answer to a question of the chat, or nothing when it is of another part.
pub fn answer(question: &str) -> Option<Answer> {
    if question.contains("Write a concise chat title") {
        return Some(Answer::Write("Decisões da Aurora".into()));
    }
    question
        .contains("meeting tool guidance")
        .then(|| NEXT.lock().unwrap().pop())?
}

fn says(answers: impl IntoIterator<Item = Answer>) {
    let mut answers: Vec<_> = answers.into_iter().collect();
    answers.reverse();
    *NEXT.lock().unwrap() = answers;
}

fn ask(cx: &mut HeadlessAppContext, text: &str) {
    cx.update(|cx| {
        assistant(cx).update(cx, |it, cx| {
            let around = Around {
                note: Some("s1".into()),
                ..Around::default()
            };
            it.set_around(around, cx);
            it.send(Topic::General, text.into(), Vec::new(), cx);
        });
    });
    std::thread::sleep(Duration::from_millis(600));
    settle(cx);
    std::thread::sleep(Duration::from_millis(300));
    settle(cx);
}

pub fn pages(
    cx: &mut HeadlessAppContext,
    main: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let window: WindowHandle<Shell> = cx
        .open_window(size(px(1200.), px(760.)), |window, cx| {
            cx.new(|cx| Shell::new(window, cx))
        })
        .unwrap();
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let name = format!("chat-{name}-{}.png", appearance.name());
        capture(cx, window, &out.join(name));
    };
    let write_with = |cx: &mut HeadlessAppContext, provider: &'static str| {
        let store = cx.update(|cx| cx.global::<Store>().clone());
        store
            .block_on(|db| async move {
                set_setting(&db, "current_llm_provider", provider.into()).await
            })
            .unwrap();
        settle(cx);
    };
    settle(cx);
    write_with(cx, "");
    click(cx, window, 80., 151.);
    click(cx, window, 340., 150.);
    picture(cx, "closed");
    press(cx, window, "ctrl-j");
    picture(cx, "not-set-up");
    write_with(cx, "custom");
    picture(cx, "suggestions");
    let chat = |cx: &mut HeadlessAppContext, change: fn(&mut ChatView, &mut Context<ChatView>)| {
        let shell = cx.update_window(window.into(), |view, _, _| view.downcast::<Shell>());
        let shell = shell.unwrap().unwrap();
        cx.update(|cx| {
            let chat = shell.read(cx).chat().clone();
            chat.update(cx, change);
        });
    };
    chat(cx, |chat, cx| chat.hears_since(8, cx));
    picture(cx, "hears");
    chat(cx, |chat, cx| {
        chat.hears_nobody(cx);
        chat.talk(cx);
    });
    picture(cx, "talks");
    chat(cx, |chat, cx| chat.hears_nobody(cx));
    // The field is new: the shortcut puts the cursor in it.
    press(cx, window, "ctrl-j");
    press(cx, window, "ctrl-j");
    press(cx, window, "@ c o n");
    picture(cx, "mentions");
    press(cx, window, "backspace backspace backspace backspace");

    says([
        Answer::Call("get_meeting", json!({ "meeting_id": "s1" })),
        Answer::Write(DECIDED.into()),
    ]);
    ask(cx, "O que decidimos na última reunião?");
    picture(cx, "answer");
    says([Answer::Call("edit_memo", json!({ "content": NOTE }))]);
    ask(cx, "Escreve na nota que a Ana aprova o texto");
    picture(cx, "edit");
    cx.update(|cx| assistant(cx).update(cx, |it, cx| it.stop(Topic::General, cx)));
    settle(cx);
    says([Answer::Refuse(401)]);
    ask(cx, "E o orçamento?");
    picture(cx, "failed");
    // The button that moves it to the side.
    click(cx, window, 1130., 133.);
    picture(cx, "panel");
    hover(cx, window, 1000., 400.);
    says([
        Answer::Call(
            "draft_email",
            json!({
                "to": ["ana@example.com"],
                "subject": "Texto do lançamento",
                "body": "Oi, Ana!\n\nVocê consegue mandar a versão final até quinta?\n\nObrigado!",
            }),
        ),
        Answer::Write("Pronto, é só revisar e abrir no seu email.".into()),
    ]);
    ask(cx, "Escreve um email para a Ana");
    picture(cx, "email");
    let new_talk = |cx: &mut HeadlessAppContext| {
        cx.update(|cx| assistant(cx).update(cx, |it, cx| it.new_talk(Topic::General, cx)));
    };
    new_talk(cx);
    let store = cx.update(|cx| cx.global::<Store>().clone());
    let servers = json!([
        echo("linear", Path::new("/dev/null")),
        { "id": "files", "name": "Arquivos", "transport": {
            "kind": "stdio", "command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem"],
        } },
    ]);
    store
        .block_on(|db| async move {
            set_setting(&db, "chat_mcp_servers", servers.to_string().into()).await
        })
        .unwrap();
    says([
        Answer::Call("mcp__Linear_Tools__read", json!({ "text": "lançamento" })),
        Answer::Call(
            "mcp__Linear_Tools__write",
            json!({ "text": "Escolher o grupo menor da primeira semana" }),
        ),
    ]);
    ask(cx, "Cria uma tarefa para o Rafa");
    picture(cx, "server");
    cx.update(|cx| assistant(cx).update(cx, |it, cx| it.stop(Topic::General, cx)));
    new_talk(cx);
    let prompts =
        json!([{ "id": "1", "name": "tldr", "text": "Resuma esta reunião em três pontos." }]);
    let skills = json!([{ "id": "1", "name": "Relatório semanal", "description": "Junta as decisões e as pendências da semana.", "content": "x", "enabled": true }]);
    let store = cx.update(|cx| cx.global::<Store>().clone());
    store
        .block_on(|db| async move {
            set_setting(&db, "chat_saved_prompts", prompts.to_string().into()).await?;
            set_setting(&db, "chat_skills", skills.to_string().into()).await
        })
        .unwrap();
    write_with(cx, "");
    cx.update_window(window.into(), |_, window, _| window.remove_window())
        .unwrap();
    let store = cx.update(|cx| cx.global::<Store>().clone());
    store
        .block_on(|db| async move { set_setting(&db, meaning::SETTING, true.into()).await })
        .unwrap();
    std::thread::sleep(Duration::from_secs(4));
    settle(cx);
    for (name, keys) in [
        ("meaning", "ctrl-k e s t r e i a"),
        ("inside", "ctrl-k g r u p o"),
    ] {
        press(cx, main, keys);
        std::thread::sleep(Duration::from_millis(500));
        settle(cx);
        std::thread::sleep(Duration::from_millis(500));
        settle(cx);
        let name = format!("search-{name}-{}.png", appearance.name());
        capture(cx, main, &out.join(name));
        press(cx, main, "escape");
    }
    for (name, page, row) in [
        ("settings", Page::Assistant, None),
        ("settings-end", Page::Assistant, Some("chat-skills")),
        ("settings-servers", Page::Assistant, Some("mcp-servers")),
        ("settings-meaning", Page::OtherModels, None),
    ] {
        cx.update(|cx| open_settings(page, row, cx));
        settle(cx);
        if row == Some("mcp-servers") {
            std::thread::sleep(Duration::from_millis(500));
            settle(cx);
        }
        let name = format!("chat-{name}-{}.png", appearance.name());
        capture(cx, main, &out.join(name));
    }
}
