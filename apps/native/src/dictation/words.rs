use gpui::SharedString;

use crate::i18n::tr;

/// What the parts that dictation shares with the current app say went wrong, in
/// the person's language. What is not known stays as it is.
pub fn in_language(message: &str) -> SharedString {
    match message.trim() {
        "Enable Librelog in System Settings > Privacy & Security > Accessibility to insert dictation into other apps." => {
            tr(
                "Enable Librelog in System Settings > Privacy & Security > Accessibility to insert dictation into other apps.",
            )
        }
        "Dictation is unavailable in password fields and while Secure Keyboard Entry is on."
        | "Dictation is unavailable in password fields and while Secure Keyboard Entry is on. Copy your last dictation from Settings > Dictation." => {
            tr("Dictation is unavailable in password fields and while Secure Keyboard Entry is on.")
        }
        "Focus an editable text field in an application with accessibility enabled. Password fields are excluded." => {
            tr(
                "Focus an editable text field in an application with accessibility enabled. Password fields are excluded.",
            )
        }
        "Focus an editable text field before dictating." => {
            tr("Focus an editable text field before dictating.")
        }
        "Finding the focused field timed out. Enable accessibility in the target app." => {
            tr("Finding the focused field timed out. Enable accessibility in the target app.")
        }
        "The focused text field changed. Copy your last dictation from Settings > Dictation."
        | "The focused field changed. Copy your last dictation from Settings > Dictation." => {
            tr("The focused field changed. The text is in the history of your dictations.")
        }
        "Could not insert text. Copy your last dictation from Settings > Dictation."
        | "This app could not insert text. Copy your last dictation from Settings > Dictation." => {
            tr("The text could not be typed. It is in the history of your dictations.")
        }
        "Release the shortcut keys before inserting text. Copy your last dictation from Settings > Dictation." => {
            tr(
                "Release the shortcut's keys for the text to be typed. It is in the history of your dictations.",
            )
        }
        "Dictation is unavailable in password fields." => {
            tr("Dictation is unavailable in password fields.")
        }
        "Your dictation is on the clipboard. Press Control+V to paste it." => {
            tr("Your dictation is on the clipboard. Press Control+V to paste it.")
        }
        "Your dictation is on the clipboard. Press Control+Shift+V to paste it." => {
            tr("Your dictation is on the clipboard. Press Control+Shift+V to paste it.")
        }
        "The selected text changed before the edit was ready. It was left unchanged." => {
            tr("The selected text changed before the edit was ready. It was left unchanged.")
        }
        "Dictation text is empty" => tr("The dictation is empty, so nothing was inserted."),
        "microphone capture failed: the microphone stopped" => {
            tr("The microphone stopped before anything was recorded.")
        }
        "voice recording is already active" => tr("Voice recording is already active."),
        "voice recording is not active" | "unknown voice recording" => {
            tr("Voice recording is not active.")
        }
        "Global shortcuts are unavailable in this desktop session." => {
            tr("Global shortcuts are unavailable in this desktop session.")
        }
        "On Wayland, this shortcut needs Ctrl, Alt or Super." => {
            tr("On Wayland, this shortcut needs Ctrl, Alt or Super.")
        }
        "Your desktop can't take this shortcut. A left or right modifier works alone; with other modifiers or a mouse button, choose either side." => {
            tr(
                "Your desktop can't take this shortcut. A left or right modifier works alone; with other modifiers or a mouse button, choose either side.",
            )
        }
        "This shortcut can't be used. Choose another one." => {
            tr("This shortcut can't be used. Choose another one.")
        }
        other => other.to_owned().into(),
    }
}
