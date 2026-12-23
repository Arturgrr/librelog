//! The speaker's name read off the window's pixels, for apps that draw it but
//! do not expose it. The recognition engine comes from outside: the app sets
//! one with [`set_window_text_reader`], and without one nothing is read.

use std::sync::OnceLock;

use super::{CallPerson, CallSpeakerReading};
use crate::meeting_ax::platform::running_apps_for_bundle;

/// One line of text and its box, as fractions of the window from its top left.
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedLine {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Reads the text in the windows of the call app's processes, on this device.
/// Called a few times a second at most, from a thread that may block.
pub trait WindowTextReader: Send + Sync {
    fn read_windows(&self, pids: &[u32]) -> Result<Vec<RecognizedLine>, String>;
}

static READER: OnceLock<Box<dyn WindowTextReader>> = OnceLock::new();

/// Sets the engine once, at start. Returns whether it was the first.
pub fn set_window_text_reader(reader: Box<dyn WindowTextReader>) -> bool {
    READER.set(reader).is_ok()
}

/// Zoom writes "Talking: Ada Lovelace" over a shared screen and in its small
/// window. Several names, separated by commas, are nobody.
fn talking(lines: &[RecognizedLine]) -> Option<&str> {
    let mut names = lines
        .iter()
        .filter_map(|line| line.text.trim().strip_prefix("Talking:"))
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.contains(','));
    let name = names.next()?;
    names.all(|other| other == name).then_some(name)
}

pub(super) fn add_talking(app_id: &str, reading: &mut CallSpeakerReading) {
    let Some(reader) = READER.get() else { return };
    let pids: Vec<u32> = running_apps_for_bundle(app_id)
        .into_iter()
        .filter_map(|(_, pid)| u32::try_from(pid).ok())
        .collect();
    if pids.is_empty() {
        return;
    }
    let Ok(lines) = reader.read_windows(&pids) else {
        return;
    };
    if let Some(name) = talking(&lines) {
        mark(name, reading);
    }
}

fn mark(name: &str, reading: &mut CallSpeakerReading) {
    let index = reading
        .people
        .iter()
        .position(|person| person.name == name)
        .unwrap_or_else(|| {
            reading.people.push(CallPerson {
                name: name.to_owned(),
                is_self: false,
            });
            reading.people.len() - 1
        });
    reading.seen = true;
    reading.speaking = Some(index as u32);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> RecognizedLine {
        RecognizedLine {
            text: text.into(),
            x: 0.0,
            y: 0.0,
            width: 0.1,
            height: 0.1,
        }
    }

    #[test]
    fn the_talking_line_names_one_person_only() {
        assert_eq!(
            talking(&[line("Slide 4"), line(" Talking: Ada Lovelace ")]),
            Some("Ada Lovelace")
        );
        assert_eq!(talking(&[line("Talking: Ada, Grace")]), None);
        assert_eq!(talking(&[line("Talking:")]), None);

        let mut reading = CallSpeakerReading::default();
        mark("Ada", &mut reading);
        mark("Ada", &mut reading);
        assert_eq!((reading.people.len(), reading.speaking), (1, Some(0)));
    }
}
