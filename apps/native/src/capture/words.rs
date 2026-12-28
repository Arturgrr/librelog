use std::collections::BTreeMap;

use anlg_capture_engine::CaptureLabels;
use anlg_capture_runtime::{Kind, Notice};
use gpui::SharedString;

use super::{Act, Toast};
use crate::{
    dictation,
    i18n::{fill, tr},
};

/// What the overlays and the cards of a screenshot say.
pub fn screenshot_labels() -> CaptureLabels {
    labels(tr("Drag to capture · Space for a window · Esc to cancel"))
}

/// And those of a recording.
pub fn recording_labels() -> CaptureLabels {
    labels(tr(
        "Drag to record · Space for a window · Return for the whole screen · Esc to cancel",
    ))
}

fn labels(area_hint: SharedString) -> CaptureLabels {
    let label = |text: SharedString| Some(text.into());
    let bar = [
        ("screenshot", tr("Screenshot")),
        ("video", tr("Video")),
        ("gif", tr("GIF")),
        ("area", tr("Area")),
        ("window", tr("Window")),
        ("screen", tr("Screen")),
        ("width", tr("Width")),
        ("height", tr("Height")),
        ("free", tr("Free")),
        ("microphone", tr("Microphone")),
        ("system_audio", tr("System audio")),
        ("camera", tr("Camera")),
        ("countdown", tr("Countdown")),
        ("capture", tr("Capture")),
        ("record", tr("Record")),
        ("close", tr("Close")),
        ("stop", tr("Stop recording")),
        ("pause", tr("Pause")),
        ("resume", tr("Resume")),
        ("restart", tr("Start over")),
        ("mute", tr("Mute the microphone")),
        ("unmute", tr("Unmute the microphone")),
        ("restart_question", tr("Start over?")),
        ("discard_question", tr("Discard?")),
    ];
    CaptureLabels {
        area_hint: label(area_hint),
        window_hint: label(tr("Click a window · Space for an area · Esc to cancel")),
        discard_question: label(tr("Discard?")),
        discard: label(tr("Discard")),
        keep: label(tr("Keep")),
        copy: label(tr("Copy")),
        save: label(tr("Save")),
        show: label(show_in_files()),
        edit: label(tr("Edit")),
        close: label(tr("Close")),
        attach: label(tr("Attach to the meeting")),
        attached: label(tr("Attached to the meeting")),
        bar: bar
            .map(|(name, text)| (name.to_owned(), text.into()))
            .into_iter()
            .collect::<BTreeMap<_, _>>(),
    }
}

pub fn show_in_files() -> SharedString {
    if cfg!(target_os = "macos") {
        tr("Show in Finder")
    } else {
        tr("Show in Files")
    }
}

/// What a capture is called where it is attached.
pub fn kind(kind: Kind) -> SharedString {
    match kind {
        Kind::Screenshot => tr("Screenshot"),
        Kind::Video => tr("Video"),
        Kind::Gif => tr("GIF"),
    }
}

pub fn act(act: &Act) -> SharedString {
    match act {
        Act::Reveal(_) => show_in_files(),
        Act::OpenScreenSettings => tr("Open System Settings"),
    }
}

pub fn say(text: SharedString) -> Toast {
    Toast {
        text,
        failed: false,
        act: None,
    }
}

pub fn fail(text: SharedString) -> Toast {
    Toast {
        failed: true,
        ..say(text)
    }
}

/// A title and what more there is to say.
fn both(title: &str, more: &str) -> SharedString {
    let title = title.trim_end_matches('.');
    format!("{title}. {more}").into()
}

pub fn notice(notice: Notice) -> Toast {
    let saved = |title: SharedString, path: String, copied| Toast {
        act: Some(Act::Reveal(path.into())),
        ..say(if copied {
            both(&title, &tr("Also copied to the clipboard."))
        } else {
            title
        })
    };
    match notice {
        Notice::CopiedToClipboard => say(tr("Copied to clipboard")),
        Notice::ScreenshotSaved { path, copied } => saved(tr("Screenshot saved"), path, copied),
        Notice::RecordingSaved { path, copied } => saved(tr("Recording saved"), path, copied),
        Notice::ScreenRecordingDenied => Toast {
            act: Some(Act::OpenScreenSettings),
            ..fail(both(
                &tr("Librelog can't capture the screen."),
                &tr(
                    "Allow Librelog in System Settings › Privacy & Security › Screen Recording, then try again.",
                ),
            ))
        },
        Notice::NeedsRestart => fail(both(
            &tr("Quit and reopen Librelog to capture the screen."),
            &tr("macOS applies the Screen Recording permission after a relaunch."),
        )),
        Notice::MicrophoneDenied => fail(tr(
            "Enable microphone permission in Settings > Privacy and permissions, or turn off recording the microphone for screen recordings.",
        )),
        Notice::Failed(failure) => problem(&failure.to_string()),
    }
}

/// What could not be done, and why.
pub fn could_not(title: SharedString, why: &str) -> Toast {
    tracing::warn!(why, "a capture and its meeting");
    fail(both(&title, &in_language(why)))
}

pub fn problem(message: &str) -> Toast {
    tracing::warn!(message, "a capture has a problem");
    let lines: Vec<_> = message.lines().map(in_language).collect();
    fail(lines.join("\n").into())
}

/// What the engine and the shortcuts say went wrong, in the person's language.
pub fn in_language(message: &str) -> SharedString {
    let message = message.trim();
    let known = match message {
        "Capture is only available in the macOS app." => {
            tr("Screenshots and recordings are only available in the macOS app.")
        }
        "Screen Recording is not allowed for Librelog." => {
            tr("Screen Recording is not allowed for Librelog.")
        }
        "A capture is already running." => tr("A screenshot or recording is already in progress."),
        "No recording is running." => tr("No recording is running."),
        "This capture is no longer in the list." => tr("This capture is no longer in the list."),
        "Only screenshots can be edited." => tr("Only screenshots can be edited."),
        "The destination must be an absolute file path." => {
            tr("Choose a folder and a file name to save to.")
        }
        "That file is a recording in your captures. Choose another name." => {
            tr("That file is a recording in your captures. Choose another name.")
        }
        "The Downloads folder could not be found." => {
            tr("The Downloads folder could not be found.")
        }
        "The meeting's note no longer exists." => tr("The meeting's note no longer exists."),
        "This shortcut is already used by Show. Choose another one." => {
            tr("This shortcut is already used by Show. Choose another one.")
        }
        "This shortcut is already used by another Librelog shortcut. Choose another one." => {
            tr("This shortcut is already used by another Librelog shortcut. Choose another one.")
        }
        _ => {
            return with_details(message).unwrap_or_else(|| dictation::words::in_language(message));
        }
    };
    known
}

/// The ones with a path or a reason in them.
fn with_details(text: &str) -> Option<SharedString> {
    let after = |start: &str| text.strip_prefix(start);
    if let Some(rest) = after("Could not capture the screen: ") {
        return Some(fill(
            tr("Could not capture the screen: {rest}"),
            "rest",
            rest,
        ));
    }
    if let Some(rest) = after("Could not write the capture: ") {
        return Some(fill(
            tr("Could not write the capture: {rest}"),
            "rest",
            rest,
        ));
    }
    if let Some(rest) = after("The edited picture is not a usable PNG: ") {
        let said = tr("The edited picture is not a usable PNG: {rest}");
        return Some(fill(said, "rest", rest));
    }
    if let Some(rest) = after("The folder must be an absolute path: ") {
        let said = tr("The folder must be an absolute path: {rest}");
        return Some(fill(said, "rest", rest));
    }
    if let Some((dir, reason)) =
        after("Librelog cannot save captures in ").and_then(|rest| rest.split_once(": "))
    {
        let said = tr("Librelog cannot save captures in {dir}: {reason}");
        return Some(fill(fill(said, "dir", dir), "reason", reason));
    }
    if let Some((dir, rest)) =
        after("Could not save the capture in ").and_then(|rest| rest.split_once(": "))
        && let Some((reason, path)) = rest.rsplit_once(". It was kept at ")
    {
        let said = tr("Could not save the capture in {dir}: {reason}. It was kept at {path}.");
        let said = fill(fill(said, "dir", dir), "reason", reason);
        return Some(fill(said, "path", path.trim_end_matches('.')));
    }
    if let Some((path, reason)) =
        after("Could not make the GIF, so the recording was kept as a movie at ")
            .and_then(|rest| rest.split_once(": "))
    {
        let said =
            tr("Could not make the GIF, so the recording was kept as a movie at {path}: {reason}");
        return Some(fill(fill(said, "path", path), "reason", reason));
    }
    if let Some((path, why)) =
        after("The capture was kept at ").and_then(|rest| rest.split_once(", but "))
    {
        let said = tr("The capture was kept at {path}, but {problem}");
        return Some(fill(fill(said, "path", path), "problem", &in_language(why)));
    }
    if let Some((reason, rest)) = after("The recording could not be finished (")
        .and_then(|rest| rest.split_once("). What was recorded is kept at "))
    {
        let said = tr(
            "The recording could not be finished ({reason}). What was recorded is kept at {path}, and Librelog adds it to your captures later.",
        );
        let end = ", and Librelog adds it to your captures later.";
        let path = rest.strip_suffix(end).unwrap_or(rest);
        return Some(fill(fill(said, "reason", reason), "path", path));
    }
    for (name, label) in [
        ("capture area", tr("Capture area")),
        ("capture full screen", tr("Capture full screen")),
        ("capture window", tr("Capture window")),
        ("record video", tr("Record screen")),
        ("record GIF", tr("Record GIF")),
    ] {
        if let Some(reason) = after(&format!("Could not register the {name} shortcut. ")) {
            let said = tr("Could not register the {label} shortcut. {reason}");
            let said = fill(said, "label", &label);
            return Some(fill(said, "reason", &in_language(reason)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_with_a_path_and_a_reason_keep_both() {
        for text in [
            "The recording could not be finished (it broke). What was recorded is kept at /a/b.mp4, and Librelog adds it to your captures later.",
            "Could not save the capture in /a: it is full: 0 bytes. It was kept at /b/c.png.",
            "Could not make the GIF, so the recording was kept as a movie at /a.mp4: no ffmpeg",
            "The capture was kept at /a.png, but Only screenshots can be edited.",
            "Librelog cannot save captures in /a: denied",
            "Could not write the capture: denied",
        ] {
            assert_eq!(in_language(text), text);
        }
        assert_eq!(
            in_language("Could not register the record GIF shortcut. No recording is running."),
            "Could not register the Record GIF shortcut. No recording is running."
        );
    }
}
