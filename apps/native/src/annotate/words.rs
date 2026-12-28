use anlg_annotate_engine::CapsuleLabels;
use anlg_annotate_runtime::{Finalized, Notice, Place};
use gpui::SharedString;

use super::{Act, Toast};
use crate::{
    dictation,
    i18n::{fill, tr},
};

pub fn labels() -> CapsuleLabels {
    let label = |text: SharedString| Some(text.into());
    CapsuleLabels {
        discard_question: label(tr("Discard?")),
        discard: label(tr("Discard")),
        keep: label(tr("Keep")),
        draw: label(tr("Draw")),
        stop: label(tr("Stop")),
        unheard: label(tr("The narration isn't being recorded")),
        area_hint: label(tr(
            "Drag to record · Space for a window · Return for the whole screen · Esc to cancel",
        )),
        window_hint: label(tr("Click a window · Space for an area · Esc to cancel")),
    }
}

fn say(text: SharedString) -> Toast {
    Toast {
        text,
        failed: false,
        act: None,
    }
}

fn fail(text: SharedString) -> Toast {
    Toast {
        failed: true,
        ..say(text)
    }
}

fn both(title: SharedString, more: SharedString) -> SharedString {
    format!("{title} {more}").into()
}

pub fn ready(finalized: Finalized, last: Option<Place>) -> Toast {
    let title = format!("{}.", tr("Annotation ready"));
    let (text, act) = match last {
        Some(place) => (
            fill(
                tr("Its summary is on the clipboard. Last time you pasted it into {0}."),
                "0",
                &place.name(),
            ),
            Act::PasteInto(finalized, place),
        ),
        None => (
            tr(
                "Its summary is on the clipboard. Use your Paste last annotation shortcut in your coding agent to paste it with its image.",
            ),
            Act::Reveal(finalized.contact_sheet.into()),
        ),
    };
    Toast {
        act: Some(act),
        ..say(both(title.into(), text))
    }
}

pub fn not_pasted(place: &Place) -> Toast {
    let title = fill(tr("Could not paste into {0}"), "0", &place.app);
    fail(both(
        format!("{title}.").into(),
        tr("Its window may be closed. The summary is on the clipboard."),
    ))
}

pub fn act(act: &Act) -> SharedString {
    match act {
        Act::PasteInto(..) => tr("Paste there"),
        Act::Reveal(_) if cfg!(target_os = "macos") => tr("Show in Finder"),
        Act::Reveal(_) => tr("Show in folder"),
        Act::OpenScreenSettings => tr("Open System Settings"),
    }
}

pub fn notice(notice: Notice) -> Toast {
    match notice {
        Notice::ScreenRecordingDenied => Toast {
            act: Some(Act::OpenScreenSettings),
            ..fail(both(
                tr("Librelog can't record the screen."),
                tr(
                    "Allow Librelog in System Settings › Privacy & Security › Screen Recording, then try again.",
                ),
            ))
        },
        Notice::NeedsRestart => fail(both(
            tr("Quit and reopen Librelog to record the screen."),
            tr("macOS applies the Screen Recording permission after a relaunch."),
        )),
        Notice::MicrophoneDenied => fail(both(
            tr("This annotation records the screen without narration."),
            tr("Enable microphone permission in Settings > Privacy and permissions to narrate."),
        )),
        Notice::NarrationLost => fail(both(
            tr("The narration isn't being recorded."),
            tr(
                "The microphone stopped or could not be opened. The screen keeps recording, and the narration resumes if the microphone comes back.",
            ),
        )),
        Notice::NarrationBack => say(tr("The microphone is recording the narration again.")),
        Notice::TranscriptionFailed(failure) => {
            tracing::warn!(%failure, "a narration was not transcribed");
            fail(tr(
                "The narration could not be transcribed. The annotation is saved without it.",
            ))
        }
        Notice::TranscriptionWaiting => {
            let more = if cfg!(target_os = "macos") {
                tr(
                    "Another recording is being transcribed on this Mac. The annotation will be ready when it finishes.",
                )
            } else {
                tr(
                    "Another recording is being transcribed on this computer. The annotation will be ready when it finishes.",
                )
            };
            let title = format!("{}.", tr("Waiting to transcribe the narration"));
            say(both(title.into(), more))
        }
        Notice::NothingToPaste => say(tr("There's no annotation to paste yet.")),
        Notice::Busy => say(tr("Another annotation is being recorded or prepared.")),
        Notice::StillPreparing => say(both(
            tr("The annotation is still being prepared."),
            tr("Paste it again once the capsule shows it is ready."),
        )),
        Notice::PrivacyMode => fail(tr("Show is paused while Privacy Mode is on.")),
        Notice::Failed(failure) => problem(&failure.to_string()),
    }
}

pub fn problem(message: &str) -> Toast {
    tracing::warn!(message, "an annotation has a problem");
    fail(in_language(message))
}

/// What the engine and the shortcuts say went wrong, in the person's language.
fn in_language(message: &str) -> SharedString {
    match message.trim() {
        "Screen Recording is not allowed for Librelog." => {
            tr("Screen Recording is not allowed for Librelog.")
        }
        "An annotation is already starting."
        | "An annotation is already recording."
        | "An annotation is already finishing." => tr("An annotation is already in progress."),
        "No speech was detected in the audio." => tr("No speech was detected in the audio."),
        "No annotation is recording." => tr("No annotation is recording."),
        "This annotation is no longer waiting to be finished." => {
            tr("This annotation is no longer waiting to be finished.")
        }
        "Escape is reserved for cancelling dictation. Choose another key." => {
            tr("Escape is reserved for cancelling dictation. Choose another key.")
        }
        "This shortcut already starts dictation. Choose another one." => {
            tr("This shortcut already starts dictation. Choose another one.")
        }
        "This shortcut already pastes the last dictation. Choose another one." => {
            tr("This shortcut already pastes the last dictation. Choose another one.")
        }
        "This shortcut already switches the dictation preset. Choose another one." => {
            tr("This shortcut already switches the dictation preset. Choose another one.")
        }
        "This shortcut is already used by Show. Choose another one." => {
            tr("This shortcut is already used by Show. Choose another one.")
        }
        "This shortcut is already used by another Librelog shortcut. Choose another one." => {
            tr("This shortcut is already used by another Librelog shortcut. Choose another one.")
        }
        "This shortcut is already used by Screenshots. Choose another one." => {
            tr("This shortcut is already used by Screenshots. Choose another one.")
        }
        other => dictation::words::in_language(other),
    }
}
