use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anlg_audio::{AudioProvider, CaptureConfig, CaptureFrame, CaptureStream, Error};
use anlg_dictation_engine::{
    insertion::{InsertMode, field::DictationField},
    target_app::TargetApp,
    voice_turn::VoiceTurn,
};
use anlg_dictation_runtime::{DictationOutcome, DictationPhase, DictationStatus};
use anlg_dictation_sounds::DictationCue;
use anlg_global_shortcuts::{Event, ShortcutEvent};
use futures::stream;
use gpui::{Entity, TestAppContext};
use serde_json::{Value, json};

use super::{
    Aim, Deed, Dictated, Dictation, Gauged, Hears, Hold, Listening, Model as Hearing, Trouble,
    VoiceCommand, WakeState, dictation, install, testing::FakeDesktop,
};
use crate::{
    audio::testing::{Answer, FakeSound, serve_model, serve_speech},
    models::{
        self, For, Model,
        testing::{FakeComputer, SPEECH, heard_here},
    },
    recorder,
    store::{self, DictationQuery, Store},
};

const VOICE: &[u8] =
    include_bytes!("../../../../crates/data/src/english_1/audio_part2_16000hz.wav");

/// A microphone where someone speaks in some of the seconds.
struct Speaker {
    speaks: fn(usize) -> bool,
}

fn always() -> Arc<Speaker> {
    Arc::new(Speaker { speaks: |_| true })
}

/// Says a few words now and then.
fn now_and_then() -> Arc<Speaker> {
    Arc::new(Speaker {
        speaks: |second| second % 3 == 1,
    })
}

fn voice(rate: u32, size: usize, speaks: fn(usize) -> bool) -> CaptureStream {
    let voice: Arc<[f32]> = VOICE[44..]
        .as_chunks()
        .0
        .iter()
        .map(|sample| f32::from(i16::from_le_bytes(*sample)) / 32_768.)
        .collect();
    CaptureStream::new(stream::unfold(0_usize, move |at| {
        let voice = voice.clone();
        async move {
            // Faster than a person, for the tests to be short.
            let pace = Duration::from_secs_f64(size as f64 / f64::from(rate) / 4.);
            tokio::time::sleep(pace).await;
            let samples: Arc<[f32]> = (at..at + size)
                .map(|at| {
                    if speaks(at / rate as usize) {
                        voice[at % voice.len()]
                    } else {
                        0.
                    }
                })
                .collect();
            let frame = CaptureFrame {
                raw_mic: samples.clone(),
                raw_speaker: samples,
                aec_mic: None,
            };
            Some((Ok(frame), at + size))
        }
    }))
}

impl AudioProvider for Speaker {
    fn open_capture(&self, _: CaptureConfig) -> Result<CaptureStream, Error> {
        Err(Error::MicStreamInitializationFailed(
            "only dictation".into(),
        ))
    }

    fn open_speaker_capture(&self, _: u32, _: usize) -> Result<CaptureStream, Error> {
        Err(Error::MicStreamInitializationFailed(
            "only dictation".into(),
        ))
    }

    fn open_mic_capture(
        &self,
        _: Option<String>,
        rate: u32,
        size: usize,
    ) -> Result<CaptureStream, Error> {
        assert_eq!(rate, 16_000);
        Ok(voice(rate, size, self.speaks))
    }

    fn default_device_name(&self) -> String {
        "Microphone".into()
    }

    fn list_mic_devices(&self) -> Vec<String> {
        vec![self.default_device_name()]
    }

    fn play_silence(&self) -> mpsc::Sender<()> {
        mpsc::channel().0
    }

    fn play_bytes(&self, _: &'static [u8]) -> mpsc::Sender<()> {
        mpsc::channel().0
    }

    fn probe_mic(&self, _: Option<String>) -> Result<(), Error> {
        Ok(())
    }

    fn probe_speaker(&self) -> Result<(), Error> {
        Ok(())
    }
}

struct Open<'a> {
    _folder: tempfile::TempDir,
    store: Store,
    desktop: FakeDesktop,
    dictation: Entity<Dictation>,
    said: Arc<std::sync::Mutex<Vec<String>>>,
    cx: &'a mut TestAppContext,
}

/// The settings of a person who dictates with a model that says `heard`.
fn settings(heard: &str) -> Vec<(&'static str, Value)> {
    let answer = json!({ "text": heard }).to_string();
    let address = serve_speech(move || (200, answer.clone())).unwrap();
    vec![
        ("dictation_enabled", true.into()),
        ("dictation_sounds", true.into()),
        ("dictation_cleanup", false.into()),
        ("dictation_shortcuts", r#"["F8"]"#.into()),
        ("dictation_shortcut_modes", r#"["hold"]"#.into()),
        ("dictation_memo_shortcut", "F9".into()),
        ("current_stt_provider", "openai_compatible".into()),
        ("current_stt_model", "whisper".into()),
        (
            "ai_provider:stt:openai_compatible",
            json!({ "type": "stt", "base_url": address }),
        ),
    ]
}

fn with_model(
    mut settings: Vec<(&'static str, Value)>,
    answer: impl Fn(&str) -> Answer + Send + Sync + 'static,
) -> Vec<(&'static str, Value)> {
    let address = serve_model(answer).unwrap();
    settings.extend([
        ("current_llm_provider", "ollama".into()),
        ("current_llm_model", "llama".into()),
        (
            "ai_provider:llm:ollama",
            json!({ "type": "llm", "base_url": address }),
        ),
    ]);
    settings
}

fn open<'a>(
    settings: Vec<(&'static str, Value)>,
    audio: Arc<dyn AudioProvider>,
    cx: &'a mut TestAppContext,
) -> Open<'a> {
    open_with(FakeComputer::default(), settings, audio, cx)
}

fn open_with<'a>(
    computer: FakeComputer,
    settings: Vec<(&'static str, Value)>,
    audio: Arc<dyn AudioProvider>,
    cx: &'a mut TestAppContext,
) -> Open<'a> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let keys = settings.iter().any(|(key, _)| *key == "dictation_enabled");
    store
        .block_on(|db| async move {
            for (key, value) in settings {
                store::set_setting(&db, key, value).await?;
            }
            anyhow::Ok(())
        })
        .unwrap();
    cx.executor().allow_parking();
    let desktop = FakeDesktop::default();
    desktop.computer().app = Some(TargetApp {
        name: "Letters".into(),
        id: Some("letters".into()),
    });
    let said = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let dictation = cx.update(|cx| {
        cx.set_global(store.clone());
        models::install(computer.found(), cx).unwrap();
        let none: store::Keys = Arc::new(|_| Ok(Some("secret".into())));
        crate::preferences::install(cx).unwrap();
        recorder::install(Arc::new(FakeSound { works: true }), none.clone(), cx).unwrap();
        let desk = Arc::new(desktop.clone());
        install(
            audio,
            none,
            desk,
            |_, messages| desktop.keyboard(messages),
            cx,
        )
        .unwrap();
        let said = said.clone();
        cx.subscribe(&dictation(cx), move |_, event, _| {
            said.lock().unwrap().push(match event {
                Dictated::Say(text) | Dictated::Failed(text) => text.to_string(),
                Dictated::Taught { term, text } => format!("{term}: {text}"),
            });
        })
        .detach();
        dictation(cx)
    });
    let mut open = Open {
        _folder: folder,
        store,
        desktop,
        dictation,
        said,
        cx,
    };
    if keys {
        open.until("the shortcuts", |it| {
            let computer = it.desktop.computer();
            computer
                .held
                .iter()
                .any(|hold| matches!(hold, Hold::Keys(keys) if !keys.shortcuts.is_empty()))
        });
    }
    open
}

impl Open<'_> {
    fn until(&mut self, what: &str, mut check: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        loop {
            self.cx.executor().advance_clock(Duration::from_millis(50));
            self.cx.run_until_parked();
            if check(self) {
                return;
            }
            let status = self.status();
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waiting for {what}: {status:?} {:?}",
                self.said.lock().unwrap(),
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn status(&mut self) -> DictationStatus {
        self.dictation
            .read_with(self.cx, |dictation, _| dictation.status().clone())
    }

    fn press(&mut self, event: ShortcutEvent) {
        self.desktop.press(Event::Dictation(event));
        self.cx.run_until_parked();
    }

    /// Holds the shortcut while someone speaks for a moment.
    fn speak(&mut self, source: u32) {
        self.press(ShortcutEvent::Pressed { source });
        self.until("the microphone", |it| {
            it.status().phase == DictationPhase::Recording
        });
        std::thread::sleep(Duration::from_millis(900));
    }

    fn dictate(&mut self, source: u32) {
        self.speak(source);
        self.press(ShortcutEvent::Released);
        self.until_done();
    }

    fn until_done(&mut self) {
        self.until("the end", |it| {
            let status = it.status();
            status.phase == DictationPhase::Idle && status.jobs.is_empty()
        });
    }

    fn typed(&self) -> Vec<String> {
        let computer = self.desktop.computer();
        computer.typed.iter().map(|it| it.text.clone()).collect()
    }

    fn history(&self) -> Vec<store::Dictation> {
        self.store
            .block_on(|db| async move {
                let query = DictationQuery {
                    limit: 10,
                    ..Default::default()
                };
                store::load_dictations(&db, &query).await
            })
            .unwrap()
            .list
    }
}

#[gpui::test]
fn what_is_said_is_typed_and_kept(cx: &mut TestAppContext) {
    let mut settings = settings("hello there");
    settings.push(("dictation_history_keep_audio", true.into()));
    let mut it = open(settings, always(), cx);
    it.dictate(0);

    assert_eq!(it.typed(), ["hello there"]);
    let history = it.history();
    let [entry] = &history[..] else {
        panic!("{history:?}");
    };
    assert_eq!(entry.app.as_deref(), Some("Letters"));
    assert_eq!(entry.shown_text(), "hello there");
    assert_eq!(entry.text.model.as_deref(), Some("whisper"));
    assert!(entry.inserted && entry.audio.is_some());
    assert!(entry.transcribe_ms.is_some());
    assert_eq!(it.status().outcome, DictationOutcome::Completed);
    let computer = it.desktop.computer();
    assert_eq!(
        computer.sounds[..2],
        [DictationCue::Start, DictationCue::Stop],
    );
    let active: Vec<_> = computer
        .held
        .iter()
        .filter_map(|hold| match *hold {
            Hold::Active(active, _) => Some(active),
            _ => None,
        })
        .collect();
    assert_eq!(active, [true, false]);
}

#[gpui::test]
fn the_models_of_the_computer_write_and_clean_up(cx: &mut TestAppContext) {
    let cleaner = anlg_local_llm::LlmModel::TextEdit0_8B;
    let (tell, asked) = mpsc::channel();
    let text = serve_model(move |question| {
        tell.send(question.to_owned()).unwrap();
        Answer::Write("Hello there, my friend.".into())
    });
    let speech = heard_here("so um hello there my friend");
    let computer = FakeComputer::default();
    {
        let mut shelf = computer.shelf();
        shelf
            .here
            .extend([Model::Speech(SPEECH), Model::Text(cleaner)]);
        shelf.speech = Some(serve_speech(move || (200, speech.clone())).unwrap());
        shelf.text = Some((text.unwrap(), 8_192));
    }
    let mut settings = settings("");
    settings.extend([
        ("current_stt_provider", "gguf".into()),
        ("current_stt_model", SPEECH.cli_name().into()),
        ("dictation_cleanup", true.into()),
        ("dictation_cleanup_provider", "builtin".into()),
        (
            "dictation_cleanup_model",
            "openwhispr-text-edit-0.8b".into(),
        ),
    ]);
    let mut it = open_with(computer.clone(), settings, always(), cx);
    it.dictate(0);

    assert_eq!(it.typed(), ["Hello there, my friend."]);
    // The one that only cleans up is asked in its own way.
    let asked = asked.recv().unwrap();
    assert!(asked.starts_with("Clean up this dictated transcript."));
    assert!(asked.ends_with("<transcript>\nso um hello there my friend\n</transcript>"));
    it.until("the model to be let go", |_| {
        let shelf = computer.shelf();
        shelf.held > 0 && shelf.held == shelf.let_go
    });
    let shelf = computer.shelf();
    assert!(
        shelf
            .served
            .iter()
            .all(|(whose, _)| *whose == For::Dictation)
    );
}

#[gpui::test]
fn a_model_cleans_up_what_was_said(cx: &mut TestAppContext) {
    let mut settings = with_model(settings("so um hello there my friend"), |_| {
        Answer::Write("Hello there, my friend.".into())
    });
    settings.push(("dictation_cleanup", true.into()));
    let mut it = open(settings, always(), cx);
    it.dictate(0);

    assert_eq!(it.typed(), ["Hello there, my friend."]);
    let history = it.history();
    assert_eq!(history[0].text.raw_text, "so um hello there my friend");
    assert!(history[0].refine_ms.is_some());
}

#[gpui::test]
fn selected_text_is_changed_as_was_said(cx: &mut TestAppContext) {
    let mut settings = with_model(settings("make it polite"), |asked| {
        assert!(asked.contains("give me that") && asked.contains("make it polite"));
        Answer::Write("<result>Could you give me that?</result>".into())
    });
    settings.push(("dictation_voice_edit", true.into()));
    let mut it = open(settings, always(), cx);
    it.desktop.computer().field = DictationField {
        selection: Some("give me that".into()),
        fingerprint: Some("mark".into()),
        ..Default::default()
    };
    it.dictate(0);

    let computer = it.desktop.computer();
    assert_eq!(computer.typed[0].text, "Could you give me that?");
    assert!(matches!(
        &computer.typed[0].mode,
        InsertMode::ReplaceSelection { fingerprint } if fingerprint == "mark"
    ));
    assert!(computer.typed[0].send.is_none());
}

#[gpui::test]
fn a_cancelled_dictation_types_nothing(cx: &mut TestAppContext) {
    let mut settings = settings("hello there");
    settings.push(("dictation_history_keep_cancelled", true.into()));
    let mut it = open(settings, always(), cx);
    it.speak(0);
    std::thread::sleep(Duration::from_millis(400));
    it.press(ShortcutEvent::Cancelled);
    it.until_done();

    assert_eq!(it.status().outcome, DictationOutcome::Cancelled);
    assert!(it.typed().is_empty());
    let history = it.history();
    assert_eq!(history.len(), 1);
    assert!(history[0].cancelled && history[0].audio.is_some());
    it.until("the sound", |it| {
        it.desktop.computer().sounds.contains(&DictationCue::Cancel)
    });
}

#[gpui::test]
fn a_phrase_sends_what_was_said(cx: &mut TestAppContext) {
    let mut settings = settings("hello there press enter");
    settings.extend([
        ("dictation_send_phrase", true.into()),
        ("dictation_send_phrase_text", "press enter".into()),
    ]);
    let mut it = open(settings, always(), cx);
    it.dictate(0);

    let computer = it.desktop.computer();
    assert_eq!(computer.typed[0].text, "hello there");
    let send = computer.typed[0].send.as_ref().unwrap();
    assert!(send.apps.is_empty());
    assert_eq!(send.delay_ms, 2_000);
}

#[gpui::test]
fn the_text_can_go_somewhere_else(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("said.txt");
    let mut settings = settings("hello there");
    settings.push(("dictation_output_mode", "copy".into()));
    let mut it = open(settings, always(), cx);

    it.dictate(0);
    let copied = it.desktop.computer().copied.clone();
    assert_eq!(copied.as_deref(), Some("hello there"));

    let path = file.to_str().unwrap().to_owned();
    it.store
        .block_on(|db| async move {
            store::set_setting(&db, "dictation_output_file", path.into()).await?;
            store::set_setting(&db, "dictation_output_mode", "file".into()).await
        })
        .unwrap();
    it.until("the new settings", |it| {
        it.dictation.read_with(it.cx, |dictation, _| {
            let choices = dictation.choices.as_ref().unwrap();
            matches!(choices.destination, store::Destination::File(_))
        })
    });
    it.dictate(0);
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.ends_with("] hello there\n"), "{written}");

    // The second shortcut is the one of the memos.
    it.dictate(1);
    let notes = it
        .store
        .block_on(|db| async move { store::load(&db).await })
        .unwrap()
        .notes;
    assert_eq!(notes.len(), 1);
    assert!(it.typed().is_empty());
    assert_eq!(it.history().len(), 3);
}

#[gpui::test]
fn a_dictation_that_fails_is_kept_with_its_sound(cx: &mut TestAppContext) {
    let mut settings = settings("");
    let refused = serve_speech(|| (400, "{}".into())).unwrap();
    settings.push((
        "ai_provider:stt:openai_compatible",
        json!({ "type": "stt", "base_url": refused }),
    ));
    let mut it = open(settings, always(), cx);
    it.dictate(0);

    assert_eq!(it.status().outcome, DictationOutcome::Failed);
    assert!(it.typed().is_empty());
    let history = it.history();
    assert!(history[0].failed() && history[0].audio.is_some());
    assert_eq!(it.said.lock().unwrap().len(), 1);
}

#[gpui::test]
fn nothing_starts_where_nothing_can_be_typed(cx: &mut TestAppContext) {
    let mut it = open(settings("hello there"), always(), cx);
    it.desktop.computer().refuses = Some("Focus an editable text field before dictating.".into());
    it.press(ShortcutEvent::Pressed { source: 0 });
    it.until("the refusal", |it| it.status().failure.is_some());

    assert_eq!(
        *it.said.lock().unwrap(),
        ["Focus an editable text field before dictating."],
    );
    assert!(it.history().is_empty());
}

#[gpui::test]
fn silence_is_not_transcribed(cx: &mut TestAppContext) {
    let asked = Arc::new(AtomicUsize::new(0));
    let mut settings = settings("");
    let address = serve_speech({
        let asked = asked.clone();
        move || {
            asked.fetch_add(1, Ordering::Relaxed);
            (200, r#"{ "text": "Thank you." }"#.into())
        }
    })
    .unwrap();
    settings.push((
        "ai_provider:stt:openai_compatible",
        json!({ "type": "stt", "base_url": address }),
    ));
    // A tone is no voice.
    let mut it = open(settings, Arc::new(FakeSound { works: true }), cx);
    it.dictate(0);

    assert_eq!(asked.load(Ordering::Relaxed), 0);
    assert!(it.typed().is_empty());
}

#[gpui::test]
fn dictation_that_is_off_holds_no_keys(cx: &mut TestAppContext) {
    let it = open(Vec::new(), always(), cx);
    it.cx.run_until_parked();
    let computer = it.desktop.computer();
    assert!(
        computer
            .held
            .iter()
            .all(|hold| matches!(hold, Hold::Keys(keys) if keys.shortcuts.is_empty())),
    );
}

impl Open<'_> {
    fn act(&mut self, id: &str) {
        self.until("the dictation to be free", |it| {
            it.dictation
                .read_with(it.cx, |dictation, _| !dictation.last.busy)
        });
        self.desktop.press(Event::Action { id: id.into() });
        self.cx.run_until_parked();
    }

    fn setting(&self, key: &'static str) -> String {
        self.store
            .block_on(|db| async move { store::Settings::load(&db).await })
            .unwrap()
            .text(key)
    }
}

#[gpui::test]
fn the_last_dictation_is_pasted_repeated_and_undone(cx: &mut TestAppContext) {
    let mut settings = settings("send it to jon now");
    settings.push((
        "personalization_dictionary_replacements",
        r#"[{"from":"jon","to":"John"}]"#.into(),
    ));
    let mut it = open(settings, always(), cx);
    it.desktop.press(Event::PasteLast { pick: false });
    it.until("the notice", |it| {
        let said = it.said.lock().unwrap();
        said.iter().any(|it| it.contains("no dictation to paste"))
    });
    it.dictate(0);
    let typed = it.typed()[0].clone();
    assert!(typed.contains("John"), "{typed}");

    it.desktop.press(Event::PasteLast { pick: false });
    it.until("the last one", |it| it.typed().len() == 2);
    it.act("paste-raw");
    it.until("what was heard", |it| it.typed().len() == 3);
    assert_eq!(
        it.typed()[1..],
        [typed.clone(), "send it to jon now".into()]
    );

    it.act("repeat");
    it.until("the same again", |it| it.typed().len() == 4);
    assert_eq!(it.typed()[3], typed);

    it.act("undo");
    it.until("the undoing", |it| {
        let busy = it.dictation.read_with(it.cx, |it, _| it.last.busy);
        !busy && !it.desktop.computer().undone.is_empty()
    });
    assert_eq!(it.desktop.computer().undone, [typed]);
    it.act("undo");
    it.until("that it is all undone", |it| {
        let said = it.said.lock().unwrap();
        said.iter().any(|it| it.contains("no dictation to undo"))
    });
}

#[gpui::test]
fn a_preset_waits_for_the_dictation_to_end(cx: &mut TestAppContext) {
    let preset = |id: &str, model: &str| {
        json!({
            "id": id, "language": "en", "provider": "openai_compatible", "model": model,
            "modelLabel": model,
        })
    };
    let mut settings = settings("hello there");
    settings.push((
        "dictation_presets",
        json!([preset("one", "whisper"), preset("two", "parakeet")])
            .to_string()
            .into(),
    ));
    let mut it = open(settings, always(), cx);
    it.desktop.press(Event::SwitchPreset);
    it.until("the first", |it| {
        it.setting("dictation_preset_active") == "one"
    });

    it.speak(0);
    it.desktop.press(Event::SwitchPreset);
    it.until("the notice", |it| {
        let said = it.said.lock().unwrap();
        said.iter().any(|it| it.contains("after this dictation"))
    });
    assert_eq!(it.setting("dictation_preset_active"), "one");
    it.press(ShortcutEvent::Released);
    it.until_done();
    it.until("the second", |it| {
        it.setting("dictation_preset_active") == "two"
    });
    assert_eq!(it.setting("dictation_stt_model"), "parakeet");
}

#[gpui::test]
fn a_script_changes_the_text(cx: &mut TestAppContext) {
    let mut settings = settings("hello there");
    let script =
        |id: &str, source: &str| json!({ "id": id, "name": id, "source": source, "enabled": true });
    settings.push((
        "dictation_scripts",
        json!([
            script(
                "loud",
                "export default (text: string) => text.toUpperCase();"
            ),
            script("broken", "export default () => { throw new Error('no'); };"),
        ])
        .to_string()
        .into(),
    ));
    let mut it = open(settings, always(), cx);
    it.dictate(0);
    assert_eq!(it.typed(), ["HELLO THERE"]);
    let said = it.said.lock().unwrap().join("\n");
    assert!(said.contains("broken"), "{said}");
}

#[gpui::test]
fn a_command_controls_the_computer(cx: &mut TestAppContext) {
    let mut settings = settings("command, scroll down");
    settings.push(("dictation_voice_commands", true.into()));
    let mut it = open(settings, always(), cx);
    it.dictate(0);
    it.until("the command", |it| !it.desktop.computer().ran.is_empty());
    assert!(it.typed().is_empty());
}

#[gpui::test]
fn an_app_opens_only_once_the_person_says_so(cx: &mut TestAppContext) {
    let mut settings = settings("command, open Firefox");
    settings.push(("dictation_voice_commands", true.into()));
    let mut it = open(settings, always(), cx);
    it.dictate(0);
    it.until("the question", |it| !it.cx.windows().is_empty());
    assert!(it.desktop.computer().ran.is_empty());
    let command = VoiceCommand::Open {
        app: "Firefox".into(),
    };
    it.dictation
        .update(it.cx, |it, _| it.accept(Deed::Run(command.clone())));
    it.until("the app", |it| !it.desktop.computer().ran.is_empty());
    assert_eq!(it.desktop.computer().ran, [command]);
}

#[gpui::test]
fn a_question_is_answered_in_a_window(cx: &mut TestAppContext) {
    let mut settings = with_model(settings("Hey Ana, what is this?"), |asked| {
        assert!(asked.contains("what is this") && asked.contains("a strange word"));
        Answer::Write("A **word**.".into())
    });
    settings.extend([
        ("dictation_assistant_name", "Ana".into()),
        ("dictation_answer_panel", true.into()),
        ("dictation_cleanup", true.into()),
    ]);
    let mut it = open(settings, always(), cx);
    it.desktop.computer().field = DictationField {
        selection: Some("a strange word".into()),
        selected_text: Some("a strange word".into()),
        ..Default::default()
    };
    it.dictate(0);
    it.until("the window", |it| !it.cx.windows().is_empty());
    assert!(it.typed().is_empty());
}

#[gpui::test]
fn an_edit_waits_until_it_is_inserted(cx: &mut TestAppContext) {
    let mut settings = with_model(settings("make it polite"), |asked| {
        Answer::Write(if asked.contains("shorter") {
            "<result>That, please.</result>".into()
        } else {
            "<result>Could you give me that?</result>".into()
        })
    });
    settings.extend([
        ("dictation_voice_edit", true.into()),
        ("dictation_voice_edit_preview", true.into()),
    ]);
    let mut it = open(settings, always(), cx);
    it.desktop.computer().field = DictationField {
        selection: Some("give me that".into()),
        fingerprint: Some("mark".into()),
        ..Default::default()
    };
    it.dictate(0);
    let mut draft = None;
    it.until("the draft", |it| {
        draft = it.dictation.read_with(it.cx, |it, _| it.draft.clone());
        draft.is_some()
    });
    let draft = draft.unwrap();
    assert!(it.typed().is_empty());
    draft.update(it.cx, |draft, cx| draft.change("shorter", cx));
    it.until("the change", |it| {
        draft.read_with(it.cx, |draft, _| draft.text == "That, please.")
    });
    draft.update(it.cx, |draft, cx| draft.insert(cx));
    it.until("the text", |it| !it.typed().is_empty());
    let computer = it.desktop.computer();
    assert_eq!(computer.typed[0].text, "That, please.");
    assert!(matches!(
        &computer.typed[0].mode,
        InsertMode::ReplaceSelection { fingerprint } if fingerprint == "mark"
    ));
}

#[gpui::test]
fn selected_text_is_cleaned_up(cx: &mut TestAppContext) {
    let mut settings = with_model(settings("unused"), |asked| {
        assert!(asked.contains("helo there"));
        Answer::Write("Hello there.".into())
    });
    settings.push(("dictation_typed_text_shortcut", "F7".into()));
    let mut it = open(settings, always(), cx);
    it.act("typed-text");
    it.until("why not", |it| !it.said.lock().unwrap().is_empty());
    assert!(it.typed().is_empty());
    it.desktop.computer().field = DictationField {
        selection: Some("helo there ".into()),
        fingerprint: Some("mark".into()),
        ..Default::default()
    };
    it.act("typed-text");
    it.until("the text", |it| !it.typed().is_empty());
    let computer = it.desktop.computer();
    assert_eq!(computer.typed[0].text, "Hello there. ");
    assert!(matches!(
        &computer.typed[0].mode,
        InsertMode::ReplaceSelection { fingerprint } if fingerprint == "mark"
    ));
}

#[gpui::test]
fn earlier_words_are_cleaned_up_again(cx: &mut TestAppContext) {
    let settings = with_model(settings("unused"), |asked| {
        let polite = asked.contains("Write like a poet");
        let text = if polite { "O hello!" } else { "Hello." };
        Answer::Write(text.into())
    });
    let it = open(settings, always(), cx);
    for (prompt, wanted) in [(None, "Hello."), (Some("Write like a poet"), "O hello!")] {
        let prompt = prompt.map(str::to_owned);
        let work = it.dictation.update(it.cx, |dictation, cx| {
            dictation.clean_again("um hello".into(), prompt, cx)
        });
        let done = it.cx.foreground_executor().block_test(work);
        assert_eq!(done, Ok((wanted.to_owned(), None)));
    }
    assert!(it.typed().is_empty() && it.history().is_empty());
}

#[gpui::test]
fn a_term_is_taught_by_saying_it(cx: &mut TestAppContext) {
    let mut it = open(settings("libre log"), always(), cx);
    it.dictation.update(it.cx, |dictation, cx| {
        dictation.teach(Some("LibreLog".into()), cx);
    });
    it.dictate(0);
    assert!(it.typed().is_empty());
    assert_eq!(it.said.lock().unwrap()[..], ["LibreLog: libre log"]);
    it.dictate(0);
    assert_eq!(it.typed(), ["libre log"]);
}

/// The settings of a person whose dictations an audio model writes.
fn with_audio_model(
    answer: impl Fn(&str) -> Answer + Send + Sync + 'static,
) -> Vec<(&'static str, Value)> {
    let address = serve_model(answer).unwrap();
    let mut settings = settings("hello there");
    settings.extend([
        ("dictation_audio_model_provider", "openai".into()),
        ("dictation_audio_model", "gpt-audio".into()),
        (
            "ai_provider:llm:openai",
            json!({ "type": "llm", "base_url": address }),
        ),
    ]);
    settings
}

#[gpui::test]
fn an_audio_model_hears_and_writes_at_once(cx: &mut TestAppContext) {
    let settings = with_audio_model(|asked| {
        assert!(asked.contains("You turn one spoken dictation"));
        Answer::Write("Hello there, friend.".into())
    });
    let mut it = open(settings, always(), cx);
    it.dictate(0);
    assert_eq!(it.typed(), ["Hello there, friend."]);
    assert_eq!(it.history()[0].text.model.as_deref(), Some("gpt-audio"));
}

#[gpui::test]
fn the_usual_way_takes_over_from_an_audio_model(cx: &mut TestAppContext) {
    let mut it = open(with_audio_model(|_| Answer::Refuse(400)), always(), cx);
    it.dictate(0);
    assert_eq!(it.typed(), ["hello there"]);
    assert_eq!(it.history()[0].text.model.as_deref(), Some("whisper"));
}

#[gpui::test]
fn a_phrase_starts_and_ends_a_dictation(cx: &mut TestAppContext) {
    let computer = FakeComputer::default();
    let mut settings = settings("hello there stop dictation");
    settings.push(("dictation_wake_word", true.into()));
    let mut it = open_with(computer.clone(), settings, now_and_then(), cx);
    let state = |it: &mut Open| {
        it.dictation
            .read_with(it.cx, |dictation, _| dictation.wake_state().clone())
    };
    it.until("the missing model", |it| state(it) == WakeState::NoModel);
    computer.shelf().phrase = Some("Start dictation.".into());
    it.until("the microphone", |it| state(it) == WakeState::Listening);
    it.until("a dictation", |it| {
        it.status().phase == DictationPhase::Recording
    });
    computer.shelf().phrase = Some("Hello there, stop dictation.".into());
    it.until_done();
    computer.shelf().phrase = Some(String::new());
    assert_eq!(it.typed(), ["hello there"]);
}

#[gpui::test]
fn the_scratchpad_opens_and_goes_away(cx: &mut TestAppContext) {
    let mut it = open(settings("unused"), always(), cx);
    let windows = it.cx.windows().len();
    it.act("scratchpad");
    it.until("the scratchpad", |it| it.cx.windows().len() == windows + 1);
    // Behind another window, it only comes to the front.
    it.act("scratchpad");
    it.cx.run_until_parked();
    assert_eq!(it.cx.windows().len(), windows + 1);
    it.act("scratchpad");
    it.until("its end", |it| it.cx.windows().len() == windows);
}

#[gpui::test]
fn another_program_gets_the_text_of_the_dictation_it_began(cx: &mut TestAppContext) {
    use anlg_local_api::transcription_api::{
        DictationControlAction as Action, DictationControlOutcome as Outcome,
    };
    let mut it = open(settings("hello there"), always(), cx);
    let ask = |it: &mut Open, action, prints| {
        it.dictation
            .update(it.cx, |it, cx| it.control(action, prints, None, cx))
    };
    let super::Reply::Later { mut text, .. } = ask(&mut it, Action::Start, true) else {
        panic!("it did not begin");
    };
    assert!(matches!(
        ask(&mut it, Action::Start, true),
        super::Reply::Now(Outcome::Failed { code, .. }) if code == "busy"
    ));
    it.until("the microphone", |it| {
        it.status().phase == DictationPhase::Recording
    });
    std::thread::sleep(Duration::from_millis(900));
    assert!(matches!(
        ask(&mut it, Action::Stop, false),
        super::Reply::Now(Outcome::Done { changed: true, .. })
    ));
    it.until_done();
    let Some(Outcome::Printed { text, raw_text, .. }) = text.try_recv().unwrap() else {
        panic!("it has no text");
    };
    assert_eq!((&*text, &*raw_text), ("hello there", "hello there"));
    assert!(it.typed().is_empty());
    assert!(!it.history()[0].inserted);

    // Nobody waits any more.
    let super::Reply::Later { dictation, .. } = ask(&mut it, Action::Start, true) else {
        panic!("it did not begin");
    };
    it.dictation
        .update(it.cx, |it, cx| it.abandon(dictation, cx));
    it.until_done();
    assert_eq!(it.status().outcome, DictationOutcome::Cancelled);
}

#[gpui::test]
fn a_spoken_task_waits_for_the_person(cx: &mut TestAppContext) {
    use crate::coding_agent::{self, coding_agents};
    let mut it = open(settings("fix the tests"), always(), cx);
    it.cx.update(coding_agent::toggle);
    it.until("the microphone", |it| {
        it.status().phase == DictationPhase::Recording
    });
    std::thread::sleep(Duration::from_millis(900));
    it.cx.update(coding_agent::toggle);
    it.until_done();
    it.cx.run_until_parked();
    let (task, running) = it.cx.update(|cx| {
        let agents = coding_agents(cx).read(cx);
        (agents.draft.task.clone(), agents.running.len())
    });
    assert_eq!((&*task, running), ("fix the tests", 0));
    assert!(it.typed().is_empty());

    // The next press speaks another one.
    it.cx.update(coding_agent::toggle);
    it.until("the microphone", |it| {
        it.status().phase == DictationPhase::Recording
    });
}

#[gpui::test]
fn the_keyboard_layout_switches_the_preset(cx: &mut TestAppContext) {
    let mut settings = settings("unused");
    let preset = |id: &str, model: &str| json!({ "id": id, "language": id, "provider": "openai_compatible", "model": model });
    let presets = json!([preset("en", "whisper"), preset("pt", "whisper-pt")]);
    let links = json!({ "us": "en", "br": "pt" });
    settings.extend([
        ("dictation_presets", presets.to_string().into()),
        ("dictation_preset_keyboard_switch", true.into()),
        (
            "dictation_preset_keyboard_layouts",
            links.to_string().into(),
        ),
    ]);
    let mut it = open(settings, always(), cx);
    it.desktop.change_layout("us");
    it.cx.run_until_parked();
    it.desktop.change_layout("br");
    let model = |it: &mut Open| {
        let settings = it
            .store
            .block_on(|db| async move { store::Settings::load(&db).await });
        settings.unwrap().text("dictation_preset_active")
    };
    it.until("the preset", |it| model(it) == "pt");
}

#[gpui::test]
fn the_phrase_is_not_waited_for_while_the_keys_are_let_go(cx: &mut TestAppContext) {
    let computer = FakeComputer::default();
    computer.shelf().phrase = Some(String::new());
    let mut settings = settings("unused");
    settings.push(("dictation_wake_word", true.into()));
    let mut it = open_with(computer, settings, now_and_then(), cx);
    let state = |it: &mut Open| {
        it.dictation
            .read_with(it.cx, |dictation, _| dictation.wake_state().clone())
    };
    it.until("the microphone", |it| state(it) == WakeState::Listening);
    it.desktop.let_go(true);
    it.until("the pause", |it| state(it) == WakeState::Paused);
    it.desktop.let_go(false);
    it.until("the microphone", |it| state(it) == WakeState::Listening);
}

#[gpui::test]
fn another_part_of_the_app_hears_the_person_with_dictation_off(cx: &mut TestAppContext) {
    let mut settings = with_model(settings("make it polite"), |_| {
        Answer::Write("<result>Could you give me that?</result>".into())
    });
    settings.retain(|(key, _)| *key != "dictation_enabled");
    settings.extend([
        ("dictation_voice_edit", true.into()),
        ("voice_chat_shortcut", "F7".into()),
    ]);
    let mut it = open(settings, always(), cx);
    it.until("the only key that works", |it| {
        let computer = it.desktop.computer();
        computer.held.iter().any(|hold| {
            matches!(hold, Hold::Keys(keys) if keys.shortcuts.is_empty()
                && keys.actions.iter().map(|it| &*it.id).eq(["voice-chat"]))
        })
    });
    let ear = it
        .dictation
        .read_with(it.cx, |dictation, _| dictation.ear());
    let (heard, hears) = mpsc::channel();
    let listening = Listening {
        turn: Some(VoiceTurn {
            without_echo: false,
        }),
        silence: Some(Duration::from_secs(60)),
        ..Listening::default()
    };
    let tell = Box::new(move |update| {
        let _ = heard.send(update);
    });
    futures::executor::block_on(ear.listen(listening, tell)).unwrap();
    let update = hears.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(update, Hears::Speech);
    std::thread::sleep(Duration::from_millis(500));
    let words = futures::executor::block_on(ear.take(Hearing::Notes)).unwrap();
    assert_eq!(words.text, "make it polite");
    let aim = Aim {
        selection: Some("give me that".into()),
        before: None,
    };
    let refined = futures::executor::block_on(ear.refine(words.text, aim)).unwrap();
    assert!(refined.edit);
    assert_eq!(refined.text, "Could you give me that?");

    // The microphone is free again.
    let again = ear.listen(Listening::default(), Box::new(|_| {}));
    futures::executor::block_on(again).unwrap();
    ear.cancel();
    let gone = futures::executor::block_on(ear.take(Hearing::Dictation));
    assert!(gone.is_err());
}

#[gpui::test]
fn the_settings_try_the_microphone_and_a_text(cx: &mut TestAppContext) {
    let settings = with_model(settings("unused"), |_| {
        Answer::Write("Let's meet on Wednesday.".into())
    });
    let mut it = open(settings, always(), cx);
    it.until("the settings", |it| !it.desktop.computer().held.is_empty());
    let (said, levels) = mpsc::channel();
    let gauge = it.dictation.read_with(it.cx, |dictation, _| {
        dictation.gauge(move |gauged| {
            let _ = said.send(gauged);
        })
    });
    let level = levels.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(
        matches!(level, Gauged::Level(peak) if peak > 0.),
        "{level:?}"
    );
    drop(gauge);
    // It lets go of all it had, so nothing more is said.
    let end = Instant::now() + Duration::from_secs(20);
    while levels.recv_timeout(Duration::from_secs(5)).is_ok() {
        assert!(Instant::now() < end, "the level is still read");
    }

    let tried = it.dictation.read_with(it.cx, |dictation, _| {
        dictation.clean_up("um let's meet on Tuesday, no, Wednesday".into())
    });
    let tried = futures::executor::block_on(tried).unwrap();
    assert_eq!(tried.text, "Let's meet on Wednesday.");
    assert_eq!(tried.raw, None);
    let nothing = it
        .dictation
        .read_with(it.cx, |dictation, _| dictation.clean_up(" ".into()));
    let nothing = futures::executor::block_on(nothing);
    assert!(matches!(nothing, Err(Trouble::NothingHeard)));
}
