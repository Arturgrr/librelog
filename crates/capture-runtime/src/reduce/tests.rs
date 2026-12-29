use std::collections::VecDeque;

use super::*;
use crate::{
    request::{Recording, Screenshot},
    types::BarOptions,
};

const AREA: Action = Action::Screenshot(Mode::Area);
const RECORD: Action = Action::Record(Output::Mp4);
const GIF: Action = Action::Record(Output::Gif);

fn settings() -> Settings {
    Settings {
        copy: true,
        save_to_folder: true,
        folder: "/pictures".into(),
        show_card: true,
        image_format: "png".into(),
        record_fps: 30,
        record_scale: 1.0,
        record_cursor: true,
        gif_fps: 15,
        gif_max_width: 720,
        ..Settings::default()
    }
}

fn captured() -> Captured {
    Captured {
        id: "cap-1-abcd".into(),
        kind: Kind::Screenshot,
        path: "/pictures/shot.png".into(),
        in_library: false,
    }
}

/// Carries the effects out at once, as its fields say or else as they go when all is well. With
/// `holds` the selector of a recording, and `Status`, stay unanswered.
struct Run {
    runtime: Runtime,
    access: VecDeque<ScreenAccess>,
    microphone: bool,
    screenshot: Result<Option<Output>, Failure>,
    opened: Result<Opened, Failure>,
    phase: Phase,
    holds: bool,
    held: Option<Step>,
    done: Vec<Effect>,
}

impl Run {
    fn new(settings: Settings) -> Self {
        let mut runtime = Runtime::default();
        runtime.dispatch(Event::Settings(settings));
        Self {
            runtime,
            access: VecDeque::new(),
            microphone: true,
            screenshot: Ok(None),
            opened: Ok(Opened::Recording(None)),
            phase: Phase::Idle,
            holds: false,
            held: None,
            done: Vec::new(),
        }
    }

    fn on(&mut self, event: Event) {
        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            for effect in self.runtime.dispatch(event) {
                self.done.push(effect.clone());
                events.extend(self.answer(effect));
            }
        }
    }

    fn press(&mut self, action: Action) {
        self.on(Event::Shortcut(action));
    }

    fn answer(&mut self, effect: Effect) -> Option<Event> {
        let failed = |step| move |failure| Event::StepFailed { step, failure };
        Some(match effect {
            Effect::ProbeScreenRecording { step } | Effect::RequestScreenRecording { step } => {
                let access = self.access.pop_front().unwrap_or(ScreenAccess::Granted);
                Event::ScreenRecording { step, access }
            }
            Effect::CheckMicrophone { step } => {
                let allowed = self.microphone;
                Event::Microphone { step, allowed }
            }
            Effect::Screenshot { step, .. } => self
                .screenshot
                .clone()
                .map(|switched| Event::Screenshot { step, switched })
                .unwrap_or_else(failed(step)),
            Effect::Record { step, .. } | Effect::Status { step } if self.holds => {
                self.held = Some(step);
                return None;
            }
            Effect::Record { step, .. } => self
                .opened
                .clone()
                .map(|opened| Event::Opened { step, opened })
                .unwrap_or_else(failed(step)),
            Effect::Stop { step } => Event::Stopped { step },
            Effect::Status { step } => {
                let phase = self.phase;
                Event::Status { step, phase }
            }
            _ => return None,
        })
    }

    fn at(&self) -> Phase {
        self.runtime.state().phase()
    }

    fn screenshots(&self) -> Vec<&Screenshot> {
        let requests = self.done.iter().filter_map(|effect| match effect {
            Effect::Screenshot { request, .. } => Some(request),
            _ => None,
        });
        requests.collect()
    }

    fn recordings(&self) -> Vec<&Recording> {
        let requests = self.done.iter().filter_map(|effect| match effect {
            Effect::Record { request, .. } => Some(request),
            _ => None,
        });
        requests.collect()
    }

    fn notices(&self) -> Vec<&Notice> {
        let notices = self.done.iter().filter_map(|effect| match effect {
            Effect::Notify(notice) => Some(notice),
            _ => None,
        });
        notices.collect()
    }

    fn count(&self, is: impl Fn(&Effect) -> bool) -> usize {
        self.done.iter().filter(|effect| is(effect)).count()
    }
}

#[test]
fn takes_a_screenshot_built_from_the_settings_once_screen_recording_is_allowed() {
    let mut run = Run::new(settings());
    run.press(AREA);
    let request = Screenshot {
        mode: Mode::Area,
        format: anlg_capture_core::ImageFormat::Png,
        show_cursor: false,
        copy: true,
        save_dir: Some("/pictures".into()),
        folder: Some("/pictures".into()),
        show_card: true,
        bar: false,
        adjust: false,
    };
    assert_eq!(run.screenshots(), [&request]);
    assert_eq!(run.at(), Phase::Idle);
}

#[test]
fn asks_for_screen_recording_once_and_takes_nothing_when_it_is_denied() {
    let mut run = Run::new(settings());
    run.access = [ScreenAccess::NotDetermined, ScreenAccess::Denied].into();
    run.press(AREA);
    let asks = run.count(|effect| matches!(effect, Effect::RequestScreenRecording { .. }));
    assert_eq!(asks, 1);
    assert_eq!(run.notices(), [&Notice::ScreenRecordingDenied]);
    assert!(run.screenshots().is_empty());
    assert_eq!(run.at(), Phase::Idle);
}

#[test]
fn stops_the_running_recording_when_a_record_shortcut_is_pressed_again() {
    for second in [RECORD, GIF] {
        let mut run = Run::new(settings());
        run.press(RECORD);
        let request = run.recordings()[0];
        assert_eq!((request.output, request.fps), (Output::Mp4, 30));
        assert!(request.show_cursor);
        assert_eq!(run.at(), Phase::Recording);

        run.press(AREA);
        assert_eq!(run.at(), Phase::Recording);
        run.press(second);
        let stops = run.count(|effect| matches!(effect, Effect::Stop { .. }));
        assert_eq!((stops, run.recordings().len()), (1, 1));
        assert_eq!(run.at(), Phase::Idle);
    }
}

#[test]
fn does_not_record_with_the_microphone_until_it_is_allowed() {
    let mut run = Run::new(Settings {
        microphone: true,
        ..settings()
    });
    run.microphone = false;
    run.press(GIF);
    assert_eq!(run.notices(), [&Notice::MicrophoneDenied]);
    assert!(run.recordings().is_empty());
    assert_eq!(run.at(), Phase::Idle);

    run.microphone = true;
    run.press(GIF);
    assert!(run.recordings()[0].microphone);
}

#[test]
fn opens_the_bar_with_the_microphone_off_while_it_is_not_allowed() {
    let mut run = Run::new(Settings {
        microphone: true,
        bar: true,
        ..settings()
    });
    run.microphone = false;
    run.press(RECORD);
    assert!(!run.recordings()[0].microphone);
    assert!(run.notices().is_empty());
}

#[test]
fn a_cards_buttons_open_the_editor_and_the_file() {
    let mut run = Run::new(settings());
    let id = captured().id;
    run.on(Event::CardEdit { id: id.clone() });
    run.on(Event::CardOpen { id: id.clone() });
    assert_eq!(
        run.done,
        [
            Effect::OpenEditor { id: id.clone() },
            Effect::OpenCapture { id }
        ]
    );
}

#[test]
fn opens_the_editor_when_asked_and_tells_about_a_capture_no_card_shows() {
    let taken = |in_front| Event::Captured {
        captured: captured(),
        in_front,
    };
    let mut editor = Run::new(Settings {
        open_editor: true,
        ..settings()
    });
    editor.on(taken(true));
    assert_eq!(editor.done, [Effect::OpenEditor { id: captured().id }]);

    let mut no_card = Run::new(Settings {
        show_card: false,
        ..settings()
    });
    no_card.on(taken(false));
    assert!(no_card.done.is_empty());
    no_card.on(taken(true));
    let captured = Captured {
        in_library: true,
        ..captured()
    };
    no_card.on(Event::Captured {
        captured,
        in_front: true,
    });
    let saved = Notice::ScreenshotSaved {
        path: "/pictures/shot.png".into(),
        copied: true,
    };
    assert_eq!(no_card.notices(), [&saved, &Notice::CopiedToClipboard]);
}

#[test]
fn tells_a_failure_and_goes_where_the_engine_is() {
    let mut run = Run::new(settings());
    let failure = Failure::of("Could not capture the screen: stream");
    run.opened = Err(failure.clone());
    run.press(RECORD);
    assert_eq!(run.notices(), [&Notice::Failed(failure)]);
    assert_eq!(
        run.count(|effect| matches!(effect, Effect::Status { .. })),
        1
    );
    assert_eq!(run.at(), Phase::Idle);
}

#[test]
fn ignores_a_press_the_engine_is_too_busy_for() {
    let mut run = Run::new(settings());
    run.screenshot = Err(Failure::of("A capture is already running."));
    run.phase = Phase::Selecting;
    run.press(AREA);
    assert!(run.notices().is_empty());
    assert_eq!(run.at(), Phase::Selecting);
    run.press(Action::Screenshot(Mode::Window));
    assert_eq!(run.screenshots().len(), 1);
}

#[test]
fn takes_a_recordings_selector_down_when_its_shortcut_is_pressed_again() {
    let mut run = Run::new(settings());
    run.holds = true;
    run.press(RECORD);
    run.press(AREA);
    run.press(GIF);
    assert_eq!(run.done.last(), Some(&Effect::CancelRecording));
    run.on(Event::Opened {
        step: run.held.unwrap(),
        opened: Opened::Cancelled,
    });
    assert_eq!(run.count(|effect| matches!(effect, Effect::Stop { .. })), 0);
    assert_eq!(run.recordings().len(), 1);
    assert_eq!(run.at(), Phase::Idle);
}

#[test]
fn moves_between_a_picture_and_a_movie_from_the_selectors_bar() {
    let options = BarOptions {
        microphone: true,
        system_audio: false,
        camera: true,
        countdown_s: 5,
    };
    let mut run = Run::new(Settings {
        bar: true,
        ..settings()
    });
    run.screenshot = Ok(Some(Output::Gif));
    run.opened = Ok(Opened::Recording(Some(options)));
    run.press(Action::Screenshot(Mode::Window));
    assert_eq!(run.recordings()[0].output, Output::Gif);
    assert!(run.recordings()[0].bar);
    assert!(run.done.contains(&Effect::SaveOptions(options)));
    assert_eq!(run.at(), Phase::Recording);

    let mut back = Run::new(settings());
    back.opened = Ok(Opened::Switched);
    back.press(RECORD);
    assert_eq!(back.screenshots()[0].mode, Mode::Area);
    assert_eq!(back.at(), Phase::Idle);
}

#[test]
fn follows_a_recording_that_ends_by_itself() {
    let mut run = Run::new(settings());
    run.press(RECORD);
    run.on(Event::RecordingEnded { discarded: false });
    assert_eq!(run.at(), Phase::Finishing);
    run.on(Event::Captured {
        captured: captured(),
        in_front: false,
    });
    assert_eq!(run.at(), Phase::Idle);
    run.press(RECORD);
    run.on(Event::RecordingEnded { discarded: true });
    assert_eq!(run.at(), Phase::Idle);
}

#[test]
fn a_recording_stopped_or_discarded_before_its_start_is_answered_stays_so() {
    let options = BarOptions {
        microphone: false,
        system_audio: true,
        camera: false,
        countdown_s: 0,
    };
    for discarded in [false, true] {
        let mut run = Run::new(settings());
        run.holds = true;
        run.press(RECORD);
        run.on(Event::RecordingStarted);
        assert_eq!(run.at(), Phase::Recording);
        if discarded {
            run.on(Event::RecordingEnded { discarded });
        } else {
            run.press(RECORD);
        }
        run.on(Event::Opened {
            step: run.held.unwrap(),
            opened: Opened::Recording(Some(options)),
        });
        assert_eq!(run.at(), Phase::Idle);
        assert!(run.done.contains(&Effect::SaveOptions(options)));
    }
}

#[test]
fn keeps_running_after_it_is_turned_off_until_it_is_idle() {
    assert!(runs(true, Phase::Idle));
    assert!(runs(false, Phase::Recording));
    assert!(!runs(false, Phase::Idle));
}
