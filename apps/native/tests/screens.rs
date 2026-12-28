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

use anlg_dictation_engine::hud::{HudAppearance, HudEvent, HudPosition};
use anlg_dictation_sounds::SoundSet;
use futures::{FutureExt as _, future::BoxFuture};
use gpui::{
    AnyWindowHandle, App, AppContext as _, HeadlessAppContext, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Task, WindowHandle, point, px,
    size,
};
use librelog_native::{
    annotate::{self, testing::FakeOutside},
    audio::testing::{
        Answer, FakeSound, say_live, serve_live, serve_model, serve_speech, write_call,
    },
    dictation::{self, hud::indicator::Indicator, testing::FakeDesktop},
    i18n, launch,
    lock::Locks,
    preferences::preferences,
    recorder::{self, recorder},
    store::{Ask, Keys, Store, set_setting},
    summarizer::{self, summarizer},
    transcriber::{self, transcriber},
    ui::{assets::Assets, theme::Appearance},
    views::{
        Shell,
        capture_editor::{EditorWindow, Source},
        settings::{Computer, Found, Page, ThisComputer, open_settings},
    },
};

/// How far down the list the locked note is.
const LOCKED: f32 = 440.;
/// The note with a picture and files.
const ILLUSTRATED: &str = "5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33";
const SUMMARY: &str = "# Tela inicial\n\n- A equipe escolheu a tela que abre nas **tarefas**.\n\
    - Os números do orçamento ficam na planilha.\n\n# Próximos passos\n\n- Ana manda o texto";
const SEED: &str = include_str!("screens.sql");
/// The dictation without a text.
const FAILED: &str = "00000002-0000-4000-8000-000000000000";
const DICTATIONS: &str = include_str!("screens-dictations.sql");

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
        let desktop = FakeDesktop::default();
        let (sound, desk) = (FakeSound { works: true }, desktop.clone());
        dictation::install(
            Arc::new(sound),
            keys.clone(),
            Arc::new(desk),
            |_, messages| desktop.keyboard(messages),
            cx,
        )
        .unwrap();
        let outside = FakeOutside::default();
        annotate::install(keys.clone(), |_, messages| outside.listen(messages), cx).unwrap();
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
        cx.update(|cx| {
            preferences(cx).update(cx, |it, cx| {
                it.set([("theme", appearance.name().into())], cx)
            });
        });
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
        click(&mut cx, window, 80., 250.);
        picture(&mut cx, "folder");
        right_click(&mut cx, window, 80., 280.);
        picture(&mut cx, "folder-menu");
        press(&mut cx, window, "up enter");
        picture(&mut cx, "folder-delete");
        press(&mut cx, window, "escape");
        right_click(&mut cx, window, 80., 280.);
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
        click(&mut cx, window, 80., 431.);
        click(&mut cx, window, 330., 103.);
        picture(&mut cx, "person");
        click(&mut cx, window, 330., 150.);
        picture(&mut cx, "organization");
        click(&mut cx, window, 80., 460.);
        picture(&mut cx, "format");
        click(&mut cx, window, 330., 137.);
        picture(&mut cx, "template");
        click(&mut cx, window, 517., 84.);
        picture(&mut cx, "template-icon");
        press(&mut cx, window, "escape");
        click(&mut cx, window, 80., 151.);
        click(&mut cx, window, 340., 150.);
        dictations(&mut cx, window, picture);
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
        dictation(&mut cx, appearance, out);
        settings(&mut cx, window, picture);
        capture_editor(&mut cx, appearance, out);
        #[cfg(target_os = "linux")]
        annotation(&mut cx, appearance, out);
    }
}

/// The computer that the settings look at.
struct Desk;

impl Computer for Desk {
    fn look(&self, _: Option<String>) -> BoxFuture<'static, Found> {
        async {
            Found {
                microphones: vec!["Built-in".into(), "Headset".into()],
                speakers: vec!["Speakers".into()],
                apps: vec!["Terminal".into(), "Slack".into()],
                opened: Some(("Built-in".into(), 2)),
            }
        }
        .boxed()
    }

    fn preview(&self, _: SoundSet, _: f32) {}
}

/// The pages of the settings, at the rows that show each part of them.
fn settings(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    cx.update(|cx| {
        cx.set_global(ThisComputer(Arc::new(Desk)));
        let modes = r#"[{"id":"m","name":"Chat","apps":["Slack"],"websites":["mail.google.com"]}]"#;
        let prompts =
            r#"[{"id":"p","name":"Email","prompt":"Write a short email.","shortcut":""}]"#;
        let terms = r#"["Librelog","Ana Prado"]"#;
        preferences(cx).update(cx, |it, cx| {
            it.set(
                [
                    ("dictation_modes", modes.into()),
                    ("dictation_cleanup_prompts", prompts.into()),
                    ("personalization_dictionary_terms", terms.into()),
                    ("dictation_cleanup", true.into()),
                ],
                cx,
            );
        });
    });
    let places = [
        ("general", Page::General, None),
        ("general-end", Page::General, Some("network-proxy")),
        ("appearance", Page::Appearance, None),
        ("shortcuts", Page::Shortcuts, None),
        ("notes", Page::Notes, None),
        ("notes-recording", Page::Notes, Some("microphone-priority")),
        ("dictation", Page::Dictation, None),
        ("dictation-voice", Page::Dictation, Some("stop-on-silence")),
        (
            "dictation-sound",
            Page::Dictation,
            Some("dictation-microphone"),
        ),
        (
            "dictation-sounds",
            Page::Dictation,
            Some("dictation-sounds"),
        ),
        (
            "dictation-indicator",
            Page::Dictation,
            Some("dictation-hud-color"),
        ),
        ("dictation-text", Page::Dictation, Some("dictation-output")),
        ("dictation-written", Page::Dictation, Some("writing-style")),
        ("dictation-ai", Page::Dictation, Some("clean-up-with-ai")),
        (
            "dictation-prompts",
            Page::Dictation,
            Some("cleanup-prompts"),
        ),
        (
            "dictation-modes",
            Page::Dictation,
            Some("spoken-mode-switch"),
        ),
        ("dictation-history", Page::Dictation, Some("keep-audio")),
        ("annotate", Page::Annotate, None),
        ("dictionary", Page::Dictionary, None),
        ("privacy", Page::Privacy, None),
    ];
    for (name, page, row) in places {
        cx.update(|cx| open_settings(page, row, cx));
        picture(cx, &format!("settings-{name}"));
        if name == "dictation-modes" {
            click(cx, window, 1112., 324.);
            picture(cx, "settings-mode");
            click(cx, window, 730., 592.);
            picture(cx, "settings-mode-choice");
            press(cx, window, "escape");
            press(cx, window, "escape");
        }
    }
}

/// The history of what was dictated.
fn dictations(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    let run = |cx: &mut HeadlessAppContext, sql: &'static str| {
        let store = cx.update(|cx| cx.global::<Store>().clone());
        store
            .block_on(|db| async move { sqlx::raw_sql(sql).execute(db.pool()).await })
            .unwrap();
    };
    click(cx, window, 80., 181.);
    picture(cx, "dictations-empty");
    // Cleaning at the start removed what no dictation had.
    let kept = cx.update(|cx| cx.global::<Store>().profile().join("dictation-history"));
    std::fs::create_dir_all(&kept).unwrap();
    for (id, seconds) in [(1, 9), (2, 6), (3, 4)] {
        let name = format!("{id:08}-0000-4000-8000-000000000000.wav");
        write_call(&kept.join(name), seconds).unwrap();
    }
    run(cx, DICTATIONS);
    picture(cx, "dictations");
    click(cx, window, 340., 150.);
    picture(cx, "dictation");
    click(cx, window, 340., 217.);
    picture(cx, "dictation-failed");
    click(cx, window, 340., 217.);
    cx.update(|cx| {
        transcriber(cx).update(cx, |transcriber, cx| {
            transcriber.transcribe_dictation(FAILED.into(), cx);
        });
    });
    picture(cx, "dictation-working");
    cx.update(|cx| {
        transcriber(cx).update(cx, |transcriber, cx| transcriber.stop_dictation(FAILED, cx));
    });
    for y in [330., 440.] {
        let held = Modifiers::control();
        press_mouse(cx, window, MouseButton::Left, held, 340., y);
    }
    picture(cx, "dictations-selected");
    run(
        cx,
        "DELETE FROM dictation_history; DELETE FROM item_folders WHERE item_type = 'dictation';",
    );
}

/// What shows over the other apps while the person dictates.
fn dictation(cx: &mut HeadlessAppContext, appearance: Appearance, out: &Path) {
    let started = |look: Option<HudAppearance>| HudEvent::Started {
        position: HudPosition::Top,
        follow_pointer: false,
        bottom_gap: None,
        appearance: look,
    };
    let preview = HudEvent::Preview {
        stable: "Bom dia, pessoal. A data continua dia 15 de janeiro, falta só o time de \
            lançamento aprovar o texto"
            .into(),
        tentative: " e eu mando a versão final".into(),
    };
    let short = HudEvent::Preview {
        stable: "Bom dia, pessoal.".into(),
        tentative: " A data continua".into(),
    };
    let own = HudAppearance {
        scale: 125,
        opacity: 80,
        color: Some(0x3b82f6),
        reduce_motion: false,
    };
    let copied = HudEvent::Copied {
        label: "Copiado".into(),
    };
    let failed = HudEvent::Failed {
        reason: Some("Não foi possível transcrever o áudio".into()),
    };
    // Each step is what is told and for how long it goes on.
    let pictures: [(&str, Vec<(HudEvent, f64)>); 6] = [
        ("recording", vec![(started(None), 1.5), (preview, 0.5)]),
        ("look", vec![(started(Some(own)), 1.5), (short, 0.5)]),
        (
            "processing",
            vec![(started(None), 1.), (HudEvent::Processing, 0.8)],
        ),
        (
            "wipe",
            vec![
                (started(None), 1.),
                (HudEvent::Processing, 0.8),
                (HudEvent::Completed, 0.15),
            ],
        ),
        (
            "copied",
            vec![
                (started(None), 1.),
                (HudEvent::Processing, 0.8),
                (copied, 0.18),
            ],
        ),
        ("failed", vec![(started(None), 1.), (failed, 0.6)]),
    ];
    for (name, steps) in pictures {
        let window = cx
            .open_window(size(px(700.), px(125.)), |_, cx| {
                cx.new(|_| Indicator::default())
            })
            .unwrap();
        for (event, seconds) in steps {
            window
                .update(cx, |indicator, _, cx| {
                    indicator.tell(&event, cx);
                    for frame in 0..(seconds * 60.) as i32 {
                        let voice = -35. + 15. * (f64::from(frame) / 3.).sin();
                        indicator.hear(10_f64.powf(voice / 20.) as f32);
                        indicator.advance(1. / 60., cx);
                    }
                })
                .unwrap();
        }
        capture(
            cx,
            window,
            &out.join(format!("dictation-hud-{name}-{}.png", appearance.name())),
        );
    }
}

/// The editor of a captured picture, on one of the pictures of before.
fn capture_editor(cx: &mut HeadlessAppContext, appearance: Appearance, out: &Path) {
    let source = Source {
        path: out.join("tasks-light.png"),
        scale: 2.,
        close_after_copy: false,
    };
    if !source.path.exists() {
        std::fs::copy(out.join("tasks-dark.png"), &source.path).unwrap();
    }
    let window = cx
        .open_window(size(px(1100.), px(760.)), |window, cx| {
            let target = Rc::new(|_, _: &mut App| Task::ready(Ok(())));
            cx.new(|cx| EditorWindow::new(source, target, window, cx))
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, _| window.activate_window())
        .unwrap();
    let drag = |cx: &mut HeadlessAppContext, from: (f32, f32), to: (f32, f32)| {
        let button = MouseButton::Left;
        let inputs = [
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position: point(px(from.0), px(from.1)),
                click_count: 1,
                ..Default::default()
            }),
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(to.0), px(to.1)),
                pressed_button: Some(button),
                ..Default::default()
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position: point(px(to.0), px(to.1)),
                click_count: 1,
                ..Default::default()
            }),
        ];
        for input in inputs {
            cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_event(input, cx);
            })
            .unwrap();
        }
        settle(cx);
    };
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        capture(
            cx,
            window,
            &out.join(format!("capture-editor{name}-{}.png", appearance.name())),
        );
    };
    settle(cx);
    picture(cx, "");
    for (tool, from, to) in [
        ("a", (640., 420.), (480., 330.)),
        ("r", (340., 250.), (560., 300.)),
        ("o", (620., 180.), (800., 260.)),
        ("h", (350., 470.), (560., 470.)),
        ("x", (640., 480.), (860., 560.)),
        ("n", (700., 340.), (700., 340.)),
        ("n", (760., 340.), (760., 340.)),
    ] {
        press(cx, window, tool);
        drag(cx, from, to);
    }
    press(cx, window, "v");
    click(cx, window, 340., 275.);
    picture(cx, "-marks");
    press(cx, window, "t");
    click(cx, window, 640., 620.);
    for key in ["shift-o", "l", "h", "e", "space", "i", "s", "t", "o"] {
        press(cx, window, key);
    }
    picture(cx, "-text");
    press(cx, window, "escape c");
    drag(cx, (250., 150.), (900., 600.));
    picture(cx, "-crop");
    press(cx, window, "enter");
    click(cx, window, 730., 22.);
    settle(cx);
    click(cx, window, 876., 203.);
    picture(cx, "-background");
    click(cx, window, 900., 98.);
    picture(cx, "-shapes");
    press(cx, window, "escape ctrl-w");
    picture(cx, "-discard");
    cx.update_window(window.into(), |_, window, _| window.remove_window())
        .unwrap();
}

fn settle(cx: &mut HeadlessAppContext) {
    for _ in 0..20 {
        cx.advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn capture(cx: &mut HeadlessAppContext, window: impl Into<AnyWindowHandle>, path: &Path) {
    let window = window.into();
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.capture_screenshot(window).unwrap().save(path).unwrap();
}

fn click(cx: &mut HeadlessAppContext, window: impl Into<AnyWindowHandle>, x: f32, y: f32) {
    press_mouse(cx, window, MouseButton::Left, Modifiers::default(), x, y);
}

fn right_click(cx: &mut HeadlessAppContext, window: impl Into<AnyWindowHandle>, x: f32, y: f32) {
    press_mouse(cx, window, MouseButton::Right, Modifiers::default(), x, y);
}

fn hover(cx: &mut HeadlessAppContext, window: impl Into<AnyWindowHandle>, x: f32, y: f32) {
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
    window: impl Into<AnyWindowHandle>,
    button: MouseButton,
    modifiers: Modifiers,
    x: f32,
    y: f32,
) {
    let window = window.into();
    let position = point(px(x), px(y));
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
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_event(input, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    settle(cx);
}

fn press(cx: &mut HeadlessAppContext, window: impl Into<AnyWindowHandle>, keys: &'static str) {
    let window = window.into();
    for key in keys.split(' ') {
        let stroke = Keystroke::parse(key).unwrap();
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_keystroke(stroke, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// What shows over the screen while an annotation is recorded.
#[cfg(target_os = "linux")]
fn annotation(cx: &mut HeadlessAppContext, appearance: Appearance, out: &Path) {
    use anlg_annotate_engine::{AnnotateSurface, CapsuleStage, InkMode};
    use librelog_native::annotate::{
        capsule::Capsule,
        ink::{Ink, Pointer},
    };

    let recording = AnnotateSurface {
        drawable: true,
        started_wall_ms: chrono::Utc::now().timestamp_millis() - 67_000,
        ..Default::default()
    };
    let at_stage = |stage| AnnotateSurface {
        stage,
        ..recording.clone()
    };
    let pictures = [
        ("recording", recording.clone()),
        (
            "drawing",
            AnnotateSurface {
                pen_on: true,
                unheard: true,
                ..recording.clone()
            },
        ),
        (
            "asking",
            AnnotateSurface {
                asking: true,
                ..recording.clone()
            },
        ),
        ("processing", at_stage(CapsuleStage::Processing)),
        ("ready", at_stage(CapsuleStage::Ready)),
        ("failed", at_stage(CapsuleStage::Failed)),
    ];
    for (name, surface) in pictures {
        let window = cx
            .open_window(size(px(216.), px(38.)), |_, cx| {
                cx.new(|cx| Capsule::new(Rc::new(|_| {}), cx))
            })
            .unwrap();
        window
            .update(cx, |capsule, _, cx| {
                capsule.follow(&surface, cx);
                capsule.hear(0.6, cx);
                capsule.advance(1.6, false);
            })
            .unwrap();
        let name = format!("annotate-capsule-{name}-{}.png", appearance.name());
        capture(cx, window, &out.join(name));
    }

    let window = cx
        .open_window(size(px(400.), px(200.)), |_, cx| {
            cx.new(|_| Ink::new(Rc::new(|_| {})))
        })
        .unwrap();
    window
        .update(cx, |ink, _, cx| {
            let surface = AnnotateSurface {
                ink: InkMode::Drag,
                ink_color: Some("#34c759".into()),
                ..recording.clone()
            };
            ink.follow(&surface, cx);
            let mut stroke = |points: Vec<(f32, f32)>| {
                for (at, (x, y)) in points.into_iter().enumerate() {
                    let kind = if at == 0 {
                        Pointer::Down
                    } else {
                        Pointer::Move
                    };
                    ink.pointer(kind, point(px(x), px(y)), cx);
                }
            };
            stroke(vec![(40., 40.)]);
            stroke(
                (0..=24)
                    .map(|step| {
                        let turn = step as f32 / 24. * std::f32::consts::TAU;
                        (200. + 120. * turn.cos(), 100. + 60. * turn.sin())
                    })
                    .collect(),
            );
        })
        .unwrap();
    let name = format!("annotate-ink-{}.png", appearance.name());
    capture(cx, window, &out.join(name));
}
