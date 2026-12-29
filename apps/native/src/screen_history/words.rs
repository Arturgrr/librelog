use anlg_screen_history::Hold;
use gpui::SharedString;

use super::Act;
use crate::{capture, i18n::tr};

pub fn act(act: &Act) -> SharedString {
    match act {
        Act::Annotate(_) => tr("Turn into an annotation"),
        Act::Reveal(_) if cfg!(target_os = "macos") => tr("Show in Finder"),
        Act::Reveal(_) => tr("Show in folder"),
    }
}

/// Why nothing is kept for now.
pub fn hold(hold: Hold) -> SharedString {
    match hold {
        Hold::Paused => tr("Paused."),
        Hold::Locked => tr("Paused while the screen is locked."),
        Hold::LockUnknown => tr("Paused: this desktop doesn't say whether the screen is locked."),
        Hold::Excluded => tr("Paused: the app or website in front is left out."),
        Hold::UnknownApp => tr("Paused: Librelog can't tell which app is in front."),
        Hold::UnverifiedBrowser => {
            tr("Paused: this browser doesn't tell which of its windows are private.")
        }
    }
}

/// What the engine says went wrong, in the person's language.
pub fn in_language(message: &str) -> SharedString {
    match message.trim() {
        "The replay is off. Turn it on in Settings first." => {
            tr("The replay is off. Turn it on in Settings first.")
        }
        "The replay is still starting, or it stopped." => {
            tr("The replay is still starting, or it stopped.")
        }
        "There is nothing to save yet." => tr("There is nothing to save yet."),
        "No screen was shared, so the replay is not running." => {
            tr("No screen was shared, so the replay is not running.")
        }
        "The desktop stopped sharing the screen." => tr("The desktop stopped sharing the screen."),
        "Librelog isn't allowed to record the screen." => {
            tr("Librelog isn't allowed to record the screen.")
        }
        "This version of Windows can't capture the screen." => {
            tr("This version of Windows can't capture the screen.")
        }
        "Windows didn't start capturing the screen." => {
            tr("Windows didn't start capturing the screen.")
        }
        "The screen can't be captured." => tr("The screen can't be captured."),
        "Reading text from the screen needs Tesseract: on Fedora `sudo dnf install tesseract tesseract-langpack-por`, on Debian or Ubuntu `sudo apt install tesseract-ocr tesseract-ocr-por`." => {
            tr(
                "Reading text from the screen needs Tesseract: on Fedora `sudo dnf install tesseract tesseract-langpack-por`, on Debian or Ubuntu `sudo apt install tesseract-ocr tesseract-ocr-por`.",
            )
        }
        "Windows has no language that can read text from pictures. Add one in Settings > Time & language > Language & region." => {
            tr(
                "Windows has no language that can read text from pictures. Add one in Settings > Time & language > Language & region.",
            )
        }
        message => capture::in_language(message),
    }
}
