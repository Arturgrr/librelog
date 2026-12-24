use std::sync::Arc;

use crate::{
    double_tap::{DoubleTapDetector, DoubleTapOutput, ModifierKey},
    hotkey::HotKey,
    processor::{Clock, HotKeyProcessor, Options, Output, SystemClock},
    tap::TapEvent,
};

/// One native shortcut that a single event tap watches for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    HotKey { hotkey: HotKey, options: Options },
    DoubleTap(ModifierKey),
}

impl From<DoubleTapOutput> for Output {
    fn from(output: DoubleTapOutput) -> Self {
        match output {
            DoubleTapOutput::Pressed => Self::StartRecording,
            DoubleTapOutput::Released => Self::StopRecording,
            DoubleTapOutput::Joined => Self::Joined,
        }
    }
}

enum Detector {
    HotKey(HotKeyProcessor),
    DoubleTap(DoubleTapDetector),
}

/// Runs every trigger on each tap event, so several shortcuts share one tap.
pub struct TriggerSet {
    detectors: Vec<Detector>,
    cancels: Box<dyn Fn() -> bool + Send>,
}

impl TriggerSet {
    pub fn new(triggers: &[Trigger]) -> Self {
        Self::with_clock(triggers, Arc::new(SystemClock))
    }

    pub fn with_clock(triggers: &[Trigger], clock: Arc<dyn Clock>) -> Self {
        let detectors = triggers
            .iter()
            .map(|trigger| match *trigger {
                Trigger::HotKey { hotkey, options } => {
                    let mut processor = HotKeyProcessor::with_clock(hotkey, clock.clone());
                    processor.set_options(options);
                    Detector::HotKey(processor)
                }
                Trigger::DoubleTap(key) => {
                    Detector::DoubleTap(DoubleTapDetector::with_clock(key, clock.clone()))
                }
            })
            .collect();
        Self {
            detectors,
            cancels: Box::new(|| true),
        }
    }

    /// Asked when Escape is pressed while a hotkey records: whether it
    /// cancels now. When it says no, the recording goes on as if Escape had
    /// not been pressed, and so does Escape held down until it repeats.
    pub fn set_cancel_gate(&mut self, cancels: impl Fn() -> bool + Send + 'static) {
        self.cancels = Box::new(cancels);
    }

    fn recording(&self) -> bool {
        self.detectors.iter().any(|detector| match detector {
            Detector::HotKey(processor) => processor.is_matched(),
            Detector::DoubleTap(_) => false,
        })
    }

    /// Returns each trigger's output by its index, and whether the event
    /// should be kept from the focused app.
    pub fn process(&mut self, event: TapEvent, active: bool) -> (Vec<(usize, Output)>, bool) {
        if let TapEvent::Key(key) = event
            && key.is_escape()
            && self.recording()
            && (key.repeat || !(self.cancels)())
        {
            return (Vec::new(), false);
        }
        let mut outputs = Vec::new();
        let mut consume = false;
        for (index, detector) in self.detectors.iter_mut().enumerate() {
            let output = match (detector, event) {
                (Detector::HotKey(processor), TapEvent::Key(key)) => {
                    let output = processor.process_key(key);
                    consume |= output.is_some_and(|output| output != Output::Joined)
                        && processor.hotkey().is_modifier_only()
                        && key.key.is_none();
                    output
                }
                (Detector::HotKey(processor), event) if event.is_click() => {
                    processor.process_mouse_click()
                }
                (Detector::DoubleTap(detector), TapEvent::Key(key)) => {
                    detector.process_key(key, active).map(Output::from)
                }
                (Detector::DoubleTap(detector), event) if event.is_click() => {
                    detector.process_mouse_click().map(Output::from)
                }
                (_, TapEvent::Mouse { .. } | TapEvent::CapsLock { .. }) => None,
            };
            if let Some(output) = output {
                outputs.push((index, output));
            }
        }
        (outputs, consume)
    }
}
