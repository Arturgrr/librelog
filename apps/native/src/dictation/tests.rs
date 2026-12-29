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
};
use anlg_dictation_runtime::{DictationOutcome, DictationPhase, DictationStatus};
use anlg_dictation_sounds::DictationCue;
use anlg_global_shortcuts::{Event, ShortcutEvent};
use futures::stream;
use gpui::{Entity, TestAppContext};
use serde_json::{Value, json};

use super::{Dictated, Dictation, Hold, dictation, install, testing::FakeDesktop};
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

/// A microphone where someone speaks.
struct Voice;

impl AudioProvider for Voice {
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
        let voice: Arc<[f32]> = VOICE[44..]
            .as_chunks()
            .0
            .iter()
            .map(|sample| f32::from(i16::from_le_bytes(*sample)) / 32_768.)
            .collect();
        Ok(CaptureStream::new(stream::unfold(0_usize, move |at| {
            let voice = voice.clone();
            async move {
                // Faster than a person, for the tests to be short.
                let pace = Duration::from_secs_f64(size as f64 / f64::from(rate) / 4.);
                tokio::time::sleep(pace).await;
                let samples: Arc<[f32]> =
                    (at..at + size).map(|at| voice[at % voice.len()]).collect();
                let frame = CaptureFrame {
                    raw_mic: samples.clone(),
                    raw_speaker: samples,
                    aec_mic: None,
                };
                Some((Ok(frame), at + size))
            }
        })))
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
        let none: store::Keys = Arc::new(|_| Ok(None));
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
            let (Dictated::Say(text) | Dictated::Failed(text)) = event;
            said.lock().unwrap().push(text.to_string());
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
    let mut it = open(settings, Arc::new(Voice), cx);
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
    let mut it = open_with(computer.clone(), settings, Arc::new(Voice), cx);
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
    let mut it = open(settings, Arc::new(Voice), cx);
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
    let mut it = open(settings, Arc::new(Voice), cx);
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
    let mut it = open(settings, Arc::new(Voice), cx);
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
    let mut it = open(settings, Arc::new(Voice), cx);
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
    let mut it = open(settings, Arc::new(Voice), cx);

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
    let mut it = open(settings, Arc::new(Voice), cx);
    it.dictate(0);

    assert_eq!(it.status().outcome, DictationOutcome::Failed);
    assert!(it.typed().is_empty());
    let history = it.history();
    assert!(history[0].failed() && history[0].audio.is_some());
    assert_eq!(it.said.lock().unwrap().len(), 1);
}

#[gpui::test]
fn nothing_starts_where_nothing_can_be_typed(cx: &mut TestAppContext) {
    let mut it = open(settings("hello there"), Arc::new(Voice), cx);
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
    let it = open(Vec::new(), Arc::new(Voice), cx);
    it.cx.run_until_parked();
    let computer = it.desktop.computer();
    assert!(
        computer
            .held
            .iter()
            .all(|hold| matches!(hold, Hold::Keys(keys) if keys.shortcuts.is_empty())),
    );
}
