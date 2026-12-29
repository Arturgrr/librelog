use anlg_global_shortcuts::{
    ActionShortcut, CaptureShortcuts, DictationShortcut, HistoryShortcuts, HotKey, Options,
    Shortcuts,
};
use tauri::Manager;

use crate::{events::DesktopShortcutsEvent, ext::ShortcutPluginExt};

#[tauri::command]
#[specta::specta]
pub(crate) async fn register_hotkey<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    hotkey: HotKey,
    options: Options,
) -> Result<(), String> {
    app.shortcut()
        .register(hotkey, options)
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn unregister_hotkey<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    app.shortcut().unregister().map_err(|e| e.to_string())
}

/// Registers every shortcut in `shortcuts`; any of them starts and stops
/// dictation, as its mode says. An empty list unregisters them all. If one
/// cannot be registered, none stay registered. Any of `cancel` cancels the
/// dictation recording or being processed, and is taken from other apps only
/// while there is one;
/// with none, no key cancels it. The Wayland portal binds its own cancel shortcut for good.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure(
    app: tauri::AppHandle,
    shortcuts: Vec<DictationShortcut>,
    cancel: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().configure(shortcuts, cancel).await
}

/// Registers `shortcut`, a key with modifiers, to paste the last dictation
/// again, replacing the previous one; `None` unregisters it. The dictation
/// shortcuts are left as they are. Fires on key press only.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_paste_last(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .configure_paste_last(shortcut)
        .await
}

/// A capture began (`active`) or ended. `by_shortcut` is false for one
/// that no dictation shortcut started, such as the CLI's: any shortcut's
/// press then stops it. The cancel shortcut is taken while it records.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_active(
    app: tauri::AppHandle,
    active: bool,
    by_shortcut: bool,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .set_active(active, by_shortcut)
        .await
}

/// Whether a dictation that no longer records can still be cancelled: the
/// cancel shortcut is then taken for it too.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_processing(app: tauri::AppHandle, processing: bool) -> Result<(), String> {
    app.state::<Shortcuts>().set_processing(processing).await
}

/// Registers Annotate's shortcut, which starts, stops and inks, and its
/// paste-last-annotation shortcut, replacing the previous ones; `None`
/// leaves one out. Each needs a key with modifiers. If one cannot be
/// registered, neither stays registered. `pen` turns drawing on and off and
/// is held only while a recording runs; Shift with a key is enough. The
/// Wayland portal binds its shortcuts once, for good, so there the pen is
/// left to the capsule.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_annotate(
    app: tauri::AppHandle,
    shortcut: Option<String>,
    paste: Option<String>,
    pen: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .configure_annotate(shortcut, paste, pen)
        .await
}

/// Checks an Annotate shortcut: a key with modifiers that none of `taken`
/// (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_annotate(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().validate_key(&shortcut, &taken)
}

/// Tells the Annotate shortcut whether a recording runs, so its next press
/// starts one or stops or inks this one.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_annotate_recording(
    app: tauri::AppHandle,
    recording: bool,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .set_annotate_recording(recording)
        .await
}

/// Registers Capture's shortcuts, replacing the previous ones; null or
/// empty leaves one unbound. Each needs a key with modifiers and none may be
/// another Librelog shortcut. Each registers on its own: when some cannot
/// be, the others still are, and the error names those that were not. Capture
/// always gives way: a dictation, paste-last or Annotate shortcut registered
/// later takes its key.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_capture(
    app: tauri::AppHandle,
    shortcuts: CaptureShortcuts,
) -> Result<(), String> {
    app.state::<Shortcuts>().configure_capture(shortcuts).await
}

/// Registers the replay and screen memory shortcuts, as [`configure_capture`]
/// does Capture's; they come as [`CaptureShortcutEvent`]s too.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_history(
    app: tauri::AppHandle,
    shortcuts: HistoryShortcuts,
) -> Result<(), String> {
    app.state::<Shortcuts>().configure_history(shortcuts).await
}

/// Checks a Capture shortcut: a key with modifiers that none of `taken` (the
/// other Librelog shortcuts, the other Capture ones included) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_capture(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().validate_key(&shortcut, &taken)
}

/// Registers the shortcut that switches dictation to its next preset,
/// replacing the previous one; `None` unregisters it. It needs a key with
/// modifiers, and gives way to every other Librelog shortcut. Fires on key
/// press only.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_dictation_preset(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .configure_dictation_preset(shortcut)
        .await
}

/// Registers the shortcut that transforms the text selected in the focused
/// app, replacing the previous one; `None` unregisters it. It needs a key
/// with modifiers, and gives way to every other Librelog shortcut. Fires once
/// the key is released, so the selection is read and replaced without its
/// modifiers held.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_typed_text(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .configure_typed_text(shortcut)
        .await
}

/// Checks a typed-text shortcut: a key with modifiers that none of `taken`
/// (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_typed_text(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().validate_key(&shortcut, &taken)
}

/// Registers the shortcut that starts a meeting recording, or stops the one
/// recording, replacing the previous one; `None` unregisters it. It needs a
/// key with modifiers, and gives way to every other Librelog shortcut. Fires
/// on key press only.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_meeting(
    app: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().configure_meeting(shortcut).await
}

/// Checks a meeting shortcut: a key with modifiers that none of `taken` (the
/// other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_meeting(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().validate_key(&shortcut, &taken)
}

/// Registers the action shortcuts, replacing the previous ones; an empty
/// list unregisters them. Each needs a key with modifiers, gives way to every
/// other Librelog shortcut, and fires once released, as
/// [`ActionShortcutEvent`] with its `id`. An id of [`alternative`]'s is one
/// more shortcut for what it names, and works as the main one does. One that can't be registered is left
/// out, and the error says why.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_actions(
    app: tauri::AppHandle,
    shortcuts: Vec<ActionShortcut>,
) -> Result<(), String> {
    app.state::<Shortcuts>().configure_actions(shortcuts).await
}

/// Checks an action shortcut: a key with modifiers that none of `taken` (the
/// other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_action(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().validate_key(&shortcut, &taken)
}

/// Sets the keys that mute a dictation while held, or turns it off (none).
/// They are taken from other apps only while a dictation records,
/// so it types as usual the rest of the time, and while held it emits
/// [`MuteShortcutEvent`] as it goes down and up. Not on Wayland, whose
/// portal binds its shortcuts for good.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_mute(
    app: tauri::AppHandle,
    shortcuts: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().configure_mute(shortcuts).await
}

/// Checks a mute key: any key alone or with modifiers that none of `taken`
/// (the other Librelog shortcuts, the cancel one included) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_mute(shortcut: String, taken: Vec<String>) -> Result<(), String> {
    anlg_global_shortcuts::validate_mute(shortcut, taken)
}

/// Sets the keys that take the autocomplete suggestion, or turns it off
/// (none); pressed and let go it emits [`AutocompleteShortcutEvent`]. It is
/// taken from other apps only while a suggestion is `showing`. Wayland's
/// portal binds its shortcuts for good, so there it is held all along and
/// needs a modifier.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_autocomplete(
    app: tauri::AppHandle,
    shortcuts: Vec<String>,
    showing: bool,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .configure_autocomplete(shortcuts, showing)
        .await
}

/// Checks the key that takes the autocomplete suggestion: any key that none
/// of `taken` (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_autocomplete(shortcut: String, taken: Vec<String>) -> Result<(), String> {
    anlg_global_shortcuts::validate_autocomplete(shortcut, taken)
}

/// Checks a dictation preset shortcut: a key with modifiers that none of
/// `taken` (the other Librelog shortcuts) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_dictation_preset(
    app: tauri::AppHandle,
    shortcut: String,
    taken: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>().validate_key(&shortcut, &taken)
}

/// Checks a dictation shortcut, which must differ from the `paste_last`
/// shortcut when there is one, from Annotate's shortcuts (`annotate`, empty
/// while Annotate is off), from Capture's (`capture`, empty while Capture
/// is off) and from the dictation preset one (`preset`).
#[tauri::command]
#[specta::specta]
pub(crate) fn validate(
    app: tauri::AppHandle,
    shortcut: String,
    paste_last: Option<String>,
    annotate: Vec<String>,
    capture: Vec<String>,
    preset: Option<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .validate(shortcut, paste_last, annotate, capture, preset)
}

/// Checks a paste-last shortcut: a key with modifiers that none of the
/// `dictation` shortcuts, Annotate's (`annotate`), Capture's (`capture`), the
/// dictation preset one (`preset`) or the `others` (the typed-text and
/// cancel ones) uses.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_paste_last(
    app: tauri::AppHandle,
    shortcut: String,
    dictation: Vec<String>,
    annotate: Vec<String>,
    capture: Vec<String>,
    preset: Option<String>,
    others: Vec<String>,
) -> Result<(), String> {
    app.state::<Shortcuts>()
        .validate_paste_last(shortcut, dictation, annotate, capture, preset, others)
}

/// Checks a cancel shortcut, which none of the `dictation` shortcuts (Dictate
/// without processing included) may be, nor any of the `others`, the rest of
/// Librelog's: taken only while dictating, it would fail to register then.
#[tauri::command]
#[specta::specta]
pub(crate) fn validate_cancel(
    shortcut: String,
    dictation: Vec<String>,
    others: Vec<String>,
) -> Result<(), String> {
    anlg_global_shortcuts::validate_cancel(shortcut, dictation, others)
}

/// What the desktop did with the shortcuts on Wayland. `unused` elsewhere,
/// and while no shortcut is set.
#[tauri::command]
#[specta::specta]
pub(crate) fn desktop_shortcuts(app: tauri::AppHandle) -> DesktopShortcutsEvent {
    app.state::<Shortcuts>().desktop_shortcuts().into()
}

/// Shows the desktop's shortcut dialog again after it was dismissed or
/// failed. Nothing happens outside Wayland.
#[tauri::command]
#[specta::specta]
pub(crate) fn ask_desktop_again(app: tauri::AppHandle) {
    app.state::<Shortcuts>().ask_desktop_again();
}

#[tauri::command]
#[specta::specta]
pub(crate) fn shortcuts_paused(app: tauri::AppHandle) -> bool {
    app.state::<Shortcuts>().paused()
}

#[tauri::command]
#[specta::specta]
pub(crate) fn set_shortcuts_paused(app: tauri::AppHandle, paused: bool) {
    app.state::<Shortcuts>().set_paused(paused);
}
