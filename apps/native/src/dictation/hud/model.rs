//! The HUD's lifecycle, ported from Hex's `src/dictation/indicator.rs` (MIT,
//! © 2026 Christopher Langton) for one dictation at a time: the phase
//! bookkeeping and how long each look shows, driving the scope. Time is passed
//! in, never read. The macOS HUD keeps the same model in Swift
//! (`crates/dictation-ui-macos`).

use anlg_dictation_engine::hud::HudEvent;

use super::scope::{Frame, Scope, Stage, loudness};

/// The loudness before any meter arrives, dBFS.
const SILENT: f64 = -120.;
/// The shortest processing look: a fast transcription still shows the light
/// passing along the traces before done clears them.
const PROCESSING_MINIMUM: f64 = 0.2;
/// How long done shows before the HUD collapses: a third into done's 0.3 s
/// wipe, so the collapse and the wipe end together.
const COMPLETED_VISIBLE: f64 = 0.1;
/// Long enough to read the notice that the text was only copied.
const COPIED_VISIBLE: f64 = 1.2;
/// The longest notice read in that time; a longer one shows as a reason does.
const SHORT_LABEL: usize = 24;
const FAILED_VISIBLE: f64 = 0.6;
/// Long enough to read why a dictation failed.
const FAILURE_REASON_VISIBLE: f64 = 3.;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Phase {
    #[default]
    Hidden,
    Recording,
    Transcribing,
    Completed,
    Cancelled,
    Failed,
}

pub struct Model {
    pub scope: Scope,
    phase: Phase,
    phase_started: f64,
    working_since: f64,
    completion_pending: bool,
    stage: Stage,
    loudness: f64,
    /// The copied notice, a hint or the failure's reason, beside the HUD while
    /// shown.
    label: Option<String>,
    visible: bool,
    active: bool,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            scope: Scope::default(),
            phase: Phase::Hidden,
            phase_started: 0.,
            working_since: 0.,
            completion_pending: false,
            stage: Stage::Recording,
            loudness: SILENT,
            label: None,
            visible: false,
            active: false,
        }
    }
}

impl Model {
    /// Since an event, until a step finds everything settled out of sight.
    pub fn active(&self) -> bool {
        self.active
    }

    /// Whether the microphone is still recorded, which is when live text shows.
    pub fn recording(&self) -> bool {
        self.phase == Phase::Recording
    }

    /// What shows in place of the live text once a dictation was only copied,
    /// or why it failed.
    pub fn notice(&self) -> Option<&str> {
        self.label.as_deref().filter(|_| self.visible)
    }

    pub fn handle(&mut self, event: &HudEvent, now: f64, reduce_motion: bool) {
        self.active = true;
        if !matches!(event, HudEvent::Preview { .. }) {
            self.label = None;
        }
        match event {
            HudEvent::Started { .. } => {
                self.enter(Phase::Recording, now);
                self.loudness = SILENT;
                self.stage = Stage::Recording;
                self.scope.restart(reduce_motion);
            }
            HudEvent::Processing => {
                if self.phase != Phase::Transcribing {
                    self.working_since = now;
                }
                self.enter(Phase::Transcribing, now);
            }
            HudEvent::Copied { .. } | HudEvent::Completed => {
                if let HudEvent::Copied { label } = event {
                    self.say(label);
                }
                if self.phase != Phase::Transcribing {
                    self.phase = Phase::Transcribing;
                    self.working_since = now;
                }
                self.completion_pending = true;
            }
            HudEvent::Hint { text } => {
                self.say(text);
                self.enter(Phase::Cancelled, now);
                self.loudness = SILENT;
            }
            HudEvent::Failed { reason } => {
                if let Some(reason) = reason.as_deref().filter(|reason| !reason.is_empty()) {
                    self.say(reason);
                }
                self.enter(Phase::Failed, now);
            }
            HudEvent::Cancelled => self.enter(Phase::Cancelled, now),
            HudEvent::Preview { .. } | HudEvent::Notice { .. } => {}
        }
    }

    fn enter(&mut self, phase: Phase, now: f64) {
        self.phase = phase;
        self.phase_started = now;
        self.completion_pending = false;
    }

    fn say(&mut self, label: &str) {
        self.label = Some(label.to_owned());
        self.visible = true;
    }

    pub fn meter(&mut self, rms: f32) {
        self.loudness = loudness(rms);
    }

    /// How long the phase shows, or `None` for as long as it lasts.
    fn shown_for(&self) -> Option<f64> {
        let label = self
            .label
            .as_ref()
            .map(|label| label.encode_utf16().count());
        match (self.phase, label) {
            (Phase::Hidden | Phase::Recording | Phase::Transcribing, _) => None,
            (Phase::Completed, None) => Some(COMPLETED_VISIBLE),
            (Phase::Completed, Some(length)) if length <= SHORT_LABEL => Some(COPIED_VISIBLE),
            (Phase::Cancelled, None) => Some(0.),
            (Phase::Failed, None) => Some(FAILED_VISIBLE),
            (_, Some(_)) => Some(FAILURE_REASON_VISIBLE),
        }
    }

    /// Advances `dt` seconds to `now`. Once everything has settled out of
    /// sight, `active` turns false.
    pub fn step(&mut self, now: f64, dt: f64, reduce_motion: bool) {
        let dt = dt.clamp(1. / 240., 1. / 20.);
        if self.completion_pending && now - self.working_since >= PROCESSING_MINIMUM {
            self.enter(Phase::Completed, now);
        }
        let finished = self
            .shown_for()
            .is_some_and(|shown| now - self.phase_started >= shown);
        self.visible = self.phase != Phase::Hidden && !finished;
        self.stage = match self.phase {
            Phase::Recording => Stage::Recording,
            Phase::Cancelled if self.visible => Stage::Recording,
            Phase::Transcribing => Stage::Processing,
            Phase::Completed => Stage::Done,
            Phase::Failed => Stage::Failed,
            Phase::Cancelled | Phase::Hidden => self.stage,
        };
        self.scope.advance(
            dt,
            Frame {
                stage: self.stage,
                visible: self.visible,
                loudness: self.loudness,
                reduce_motion,
            },
        );
        self.active = self.visible || !self.scope.settled();
    }
}

#[cfg(test)]
mod tests {
    use anlg_dictation_engine::hud::HudPosition;

    use super::*;
    use crate::dictation::hud::scope::Pose;

    const FRAME: f64 = 1. / 60.;

    fn started() -> HudEvent {
        HudEvent::Started {
            position: HudPosition::Top,
            follow_pointer: false,
            bottom_gap: None,
            appearance: None,
        }
    }

    /// Steps `model` at 60 fps from `from` for `seconds`; returns the last pose.
    fn run(model: &mut Model, from: f64, seconds: f64) -> Pose {
        for n in 1..=(seconds * 60.).round() as u32 {
            model.step(from + f64::from(n) * FRAME, FRAME, false);
        }
        model.scope.pose()
    }

    #[test]
    fn shows_processing_before_done_even_when_the_text_arrives_at_once() {
        let mut model = Model::default();
        model.handle(&started(), 0., false);
        for n in 1..=60 {
            let n = f64::from(n);
            model.meter(10_f64.powf((-40. + 15. * (n / 3.).sin()) / 20.) as f32);
            model.step(n * FRAME, FRAME, false);
        }
        let recording = model.scope.pose();
        assert!(recording.opacity > 0.98);
        assert!((recording.width - 112.).abs() < 0.5);
        assert!(
            model
                .scope
                .lines
                .iter()
                .flatten()
                .any(|(_, intensity)| *intensity > 0.45)
        );

        model.handle(&HudEvent::Processing, 1., false);
        model.handle(&HudEvent::Completed, 1., false);
        run(&mut model, 1., 0.15);
        assert_eq!(model.scope.stage, Stage::Processing);
        run(&mut model, 1.15, 0.1);
        assert_eq!(model.scope.stage, Stage::Done);
        let done = run(&mut model, 1.25, 2.);
        assert!(done.cool > 0.99);
        assert!((done.width - 76.).abs() < 0.5);
        assert!(!model.active());
    }

    #[test]
    fn records_again_over_an_earlier_dictations_processing() {
        let mut model = Model::default();
        model.handle(&started(), 0., false);
        run(&mut model, 0., 0.5);
        model.handle(&HudEvent::Processing, 0.5, false);
        run(&mut model, 0.5, 0.5);
        assert_eq!(model.scope.stage, Stage::Processing);

        model.handle(&started(), 1., false);
        run(&mut model, 1., 0.5);
        assert!(model.recording());
        assert_eq!(model.scope.stage, Stage::Recording);
        assert!(model.scope.pose().opacity > 0.98);

        model.handle(&HudEvent::Processing, 1.5, false);
        run(&mut model, 1.5, 3.);
        assert_eq!(model.scope.stage, Stage::Processing);
        assert!(model.active());

        model.handle(&HudEvent::Completed, 4.5, false);
        run(&mut model, 4.5, 2.);
        assert_eq!(model.scope.stage, Stage::Done);
        assert!(!model.active());
    }

    #[test]
    fn holds_a_copied_dictations_notice_long_enough_to_read() {
        let mut model = Model::default();
        model.handle(&started(), 0., false);
        run(&mut model, 0., 0.5);
        model.handle(&HudEvent::Processing, 0.5, false);
        let label = "Copied".to_owned();
        model.handle(&HudEvent::Copied { label }, 0.5, false);
        assert_eq!(model.notice(), Some("Copied"));
        run(&mut model, 0.5, 1.);
        assert_eq!(model.scope.stage, Stage::Done);
        assert_eq!(model.notice(), Some("Copied"));
        run(&mut model, 1.5, 2.);
        assert_eq!(model.notice(), None);
        assert!(!model.active());
    }

    #[test]
    fn holds_a_failures_reason_long_enough_to_read() {
        let mut model = Model::default();
        model.handle(&started(), 0., false);
        run(&mut model, 0., 0.5);
        let reason = Some("Couldn't transcribe".to_owned());
        model.handle(&HudEvent::Failed { reason }, 0.5, false);
        run(&mut model, 0.5, 2.9);
        assert_eq!(model.scope.stage, Stage::Failed);
        assert_eq!(model.notice(), Some("Couldn't transcribe"));
        run(&mut model, 3.4, 0.2);
        assert_eq!(model.notice(), None);
        run(&mut model, 3.6, 2.);
        assert!(!model.active());
    }

    #[test]
    fn holds_a_hint_without_a_failures_red() {
        let mut model = Model::default();
        model.handle(&started(), 0., false);
        run(&mut model, 0., 0.3);
        model.handle(&HudEvent::Processing, 0.3, false);
        let text = "Hold the shortcut".to_owned();
        model.handle(&HudEvent::Hint { text }, 0.4, false);
        assert!(run(&mut model, 0.4, 2.9).fail < 0.01);
        assert_eq!(model.notice(), Some("Hold the shortcut"));
        run(&mut model, 3.3, 2.);
        assert_eq!(model.notice(), None);
        assert!(!model.active());
    }

    #[test]
    fn turns_red_on_failure_and_only_fades_on_cancel() {
        let mut model = Model::default();
        model.handle(&started(), 0., false);
        run(&mut model, 0., 0.5);
        model.handle(&HudEvent::Failed { reason: None }, 0.5, false);
        assert!(run(&mut model, 0.5, 0.5).fail > 0.9);
        run(&mut model, 1., 1.5);
        assert!(!model.active());

        model.handle(&started(), 3., false);
        run(&mut model, 3., 0.5);
        model.handle(&HudEvent::Cancelled, 3.5, false);
        assert!(run(&mut model, 3.5, 1.5).fail < 0.01);
        assert!(!model.active());
    }
}
