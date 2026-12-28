//! Draws the main screens to `LIBRELOG_SCREENS_DIR`, in dark and in light. Does
//! nothing without it. Needs a graphics driver; a software one is enough.

use std::{
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use gpui::{
    AnyWindowHandle, AppContext as _, HeadlessAppContext, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, WindowHandle, point, px, size,
};
use librelog_native::{
    audio::testing::{
        Answer, FakeSound, say_live, serve_live, serve_model, serve_speech, write_call,
    },
    i18n, launch,
    lock::Locks,
    recorder::{self, recorder},
    store::{Ask, Keys, Store, set_setting},
    summarizer::{self, summarizer},
    transcriber::{self, transcriber},
    ui::{
        assets::Assets,
        theme::{Appearance, set_appearance},
    },
    views::Shell,
};

/// How far down the list the locked note is.
const LOCKED: f32 = 440.;
/// The note with a picture and files.
const ILLUSTRATED: &str = "5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33";
const SUMMARY: &str = "# Tela inicial\n\n- A equipe escolheu a tela que abre nas **tarefas**.\n\
    - Os números do orçamento ficam na planilha.\n\n# Próximos passos\n\n- Ana manda o texto";
const SEED: &str = include_str!("screens.sql");

fn main() {
    let Some(out) = std::env::var_os("LIBRELOG_SCREENS_DIR") else {
        return;
    };
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let store = Store::open(profile.path()).unwrap();
    store
        .block_on(|db| async move { sqlx::raw_sql(SEED).execute(db.pool()).await })
        .unwrap();
    let files = store.files();
    files
        .attachment_save(ILLUSTRATED, include_bytes!("screens.png"), "tela.png")
        .unwrap();
    files
        .attachment_save(ILLUSTRATED, b"", "Orçamento.xlsx")
        .unwrap();
    let folder = files.resolve_session_dir(ILLUSTRATED).unwrap();
    write_call(&folder.join("audio.wav"), 72).unwrap();

    // It never answers, so the progress stays on screen.
    let address = serve_speech(|| {
        loop {
            std::thread::park();
        }
    });
    let address = serde_json::json!({ "base_url": address.unwrap(), "api_key": "" });
    let works = Arc::new(AtomicBool::new(true));
    let working = works.clone();
    let model = serve_model(move |_| {
        if working.load(Ordering::Relaxed) {
            Answer::Begin(SUMMARY.into())
        } else {
            Answer::Refuse(401)
        }
    });
    let model = serde_json::json!({ "base_url": model.unwrap(), "api_key": "key" });
    let (say, lines) = mpsc::channel();
    let live = serde_json::json!({ "base_url": serve_live(lines).unwrap(), "api_key": "key" });
    store
        .block_on(|db| async move {
            set_setting(&db, "ai_provider:llm:custom", model).await?;
            set_setting(&db, "current_llm_model", "tiny".into()).await?;
            set_setting(&db, "ai_provider:stt:custom", live).await?;
            set_setting(&db, "current_stt_provider", "openai_compatible".into()).await?;
            set_setting(&db, "current_stt_model", "whisper".into()).await?;
            set_setting(&db, "ai_provider:stt:openai_compatible", address).await
        })
        .unwrap();

    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.allow_parking();
    cx.update(|cx| {
        launch::prepare(store, cx).unwrap();
        cx.set_global(Locks::new(Some(Rc::new(|_, _| {}))));
        let keys: Keys = Arc::new(|_| Ok(None));
        recorder::install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
        transcriber::install(keys.clone(), cx).unwrap();
        summarizer::install(keys, cx).unwrap();
    });
    i18n::set_language(&std::env::var("LIBRELOG_SCREENS_LANG").unwrap_or("en".into()));
    let window = cx
        .open_window(size(px(1200.), px(760.)), |window, cx| {
            cx.new(|cx| Shell::new(window, cx))
        })
        .unwrap();
    settle(&mut cx);
    let write_with = |cx: &mut HeadlessAppContext, provider: &'static str| {
        let store = cx.update(|cx| cx.global::<Store>().clone());
        store
            .block_on(|db| async move {
                set_setting(&db, "current_llm_provider", provider.into()).await
            })
            .unwrap();
    };
    for appearance in [Appearance::Dark, Appearance::Light] {
        cx.update(|cx| set_appearance(appearance, cx));
        let picture = |cx: &mut HeadlessAppContext, name: &str| {
            settle(cx);
            capture(
                cx,
                window,
                &out.join(format!("{name}-{}.png", appearance.name())),
            );
        };
        click(&mut cx, window, 80., 121.);
        picture(&mut cx, "tasks");
        click(&mut cx, window, 80., 151.);
        click(&mut cx, window, 340., 150.);
        picture(&mut cx, "note");
        click(&mut cx, window, 340., 340.);
        settle(&mut cx);
        hover(&mut cx, window, 700., 250.);
        picture(&mut cx, "note-files");
        click(&mut cx, window, 650., 24.);
        settle(&mut cx);
        click(&mut cx, window, 800., 161.);
        picture(&mut cx, "transcript");
        cx.update(|cx| {
            transcriber(cx).update(cx, |transcriber, cx| {
                transcriber.start(ILLUSTRATED.into(), None, cx);
            });
        });
        picture(&mut cx, "transcribing");
        cx.update(|cx| {
            transcriber(cx).update(cx, |transcriber, cx| transcriber.stop(ILLUSTRATED, cx));
        });
        click(&mut cx, window, 585., 24.);
        picture(&mut cx, "summary-off");
        write_with(&mut cx, "custom");
        picture(&mut cx, "summary-none");
        let write = |cx: &mut HeadlessAppContext| {
            cx.update(|cx| {
                summarizer(cx).update(cx, |summarizer, cx| {
                    summarizer.stop(ILLUSTRATED, cx);
                    summarizer.start(ILLUSTRATED.into(), Ask::default(), cx);
                });
            });
            std::thread::sleep(Duration::from_millis(800));
        };
        write(&mut cx);
        picture(&mut cx, "summary-writing");
        works.store(false, Ordering::Relaxed);
        write(&mut cx);
        picture(&mut cx, "summary-failed");
        works.store(true, Ordering::Relaxed);
        cx.update(|cx| {
            summarizer(cx).update(cx, |summarizer, cx| summarizer.dismiss(ILLUSTRATED, cx));
        });
        write_with(&mut cx, "");
        click(&mut cx, window, 340., 150.);
        settle(&mut cx);
        click(&mut cx, window, 585., 24.);
        picture(&mut cx, "summary-menu");
        press(&mut cx, window, "down down enter");
        picture(&mut cx, "summary-options");
        press(&mut cx, window, "escape");
        click(&mut cx, window, 340., LOCKED);
        picture(&mut cx, "note-locked");
        right_click(&mut cx, window, 340., LOCKED);
        picture(&mut cx, "note-menu");
        press(&mut cx, window, "escape");
        click(&mut cx, window, 340., 150.);
        click(&mut cx, window, 451., 24.);
        picture(&mut cx, "notes-view");
        press(&mut cx, window, "down down enter");
        press(&mut cx, window, "ctrl-k");
        picture(&mut cx, "search");
        press(&mut cx, window, "escape");
        click(&mut cx, window, 451., 24.);
        press(&mut cx, window, "down enter");
        click(&mut cx, window, 505., 24.);
        settle(&mut cx);
        click(&mut cx, window, 800., 300.);
        press(&mut cx, window, "end enter /");
        picture(&mut cx, "commands");
        press(&mut cx, window, "escape backspace backspace");
        click(&mut cx, window, 80., 220.);
        picture(&mut cx, "folder");
        right_click(&mut cx, window, 80., 250.);
        picture(&mut cx, "folder-menu");
        press(&mut cx, window, "up enter");
        picture(&mut cx, "folder-delete");
        press(&mut cx, window, "escape");
        right_click(&mut cx, window, 80., 250.);
        press(&mut cx, window, "down down down enter");
        picture(&mut cx, "folder-move");
        press(&mut cx, window, "escape");
        click(&mut cx, window, 80., 121.);
        click(&mut cx, window, 390., 158.);
        picture(&mut cx, "task-folders");
        press(&mut cx, window, "escape");
        hover(&mut cx, window, 500., 530.);
        click(&mut cx, window, 830., 529.);
        click(&mut cx, window, 400., 570.);
        picture(&mut cx, "task-edit");
        press(&mut cx, window, "escape escape");
        click(&mut cx, window, 80., 700.);
        picture(&mut cx, "trash");
        click(&mut cx, window, 80., 401.);
        click(&mut cx, window, 330., 103.);
        picture(&mut cx, "person");
        click(&mut cx, window, 330., 150.);
        picture(&mut cx, "organization");
        click(&mut cx, window, 80., 430.);
        picture(&mut cx, "format");
        click(&mut cx, window, 330., 137.);
        picture(&mut cx, "template");
        click(&mut cx, window, 517., 84.);
        picture(&mut cx, "template-icon");
        press(&mut cx, window, "escape");
        click(&mut cx, window, 80., 151.);
        click(&mut cx, window, 340., 150.);
        let transcribe_with = |cx: &mut HeadlessAppContext, provider: &'static str| {
            let store = cx.update(|cx| cx.global::<Store>().clone());
            store
                .block_on(|db| async move {
                    set_setting(&db, "current_stt_provider", provider.into()).await
                })
                .unwrap();
        };
        transcribe_with(&mut cx, "custom");
        cx.update(|cx| {
            recorder(cx).update(cx, |recorder, cx| recorder.start("s1".into(), cx));
        });
        std::thread::sleep(Duration::from_millis(800));
        picture(&mut cx, "recording");
        click(&mut cx, window, 682., 24.);
        for (text, start, sure) in [
            (
                "Bom dia, pessoal. A data continua dia 15 de janeiro?",
                0.,
                true,
            ),
            (
                "Continua. Falta só o time de lançamento aprovar o texto",
                1.2,
                true,
            ),
            ("e eu mando a versão final", 2.4, false),
        ] {
            say.send(say_live(text, start, sure)).unwrap();
        }
        std::thread::sleep(Duration::from_millis(800));
        picture(&mut cx, "live-transcript");
        cx.update(|cx| recorder(cx).update(cx, |recorder, cx| recorder.stop(cx)));
        std::thread::sleep(Duration::from_millis(800));
        settle(&mut cx);
        transcribe_with(&mut cx, "openai_compatible");
    }
}

fn settle(cx: &mut HeadlessAppContext) {
    for _ in 0..20 {
        cx.advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn capture(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, path: &Path) {
    let window: AnyWindowHandle = window.into();
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.capture_screenshot(window).unwrap().save(path).unwrap();
}

fn click(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, x: f32, y: f32) {
    press_mouse(cx, window, MouseButton::Left, x, y);
}

fn right_click(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, x: f32, y: f32) {
    press_mouse(cx, window, MouseButton::Right, x, y);
}

fn hover(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, x: f32, y: f32) {
    let moved = PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(x), px(y)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.dispatch_event(moved, cx);
    })
    .unwrap();
}

fn press_mouse(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    button: MouseButton,
    x: f32,
    y: f32,
) {
    let position = point(px(x), px(y));
    let modifiers = Modifiers::default();
    for input in [
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }),
    ] {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_event(input, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    settle(cx);
}

fn press(cx: &mut HeadlessAppContext, window: WindowHandle<Shell>, keys: &'static str) {
    for key in keys.split(' ') {
        let stroke = Keystroke::parse(key).unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_keystroke(stroke, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}
