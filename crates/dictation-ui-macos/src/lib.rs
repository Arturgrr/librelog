use std::time::Duration;

use swift_rs::{Bool, SRString, swift};

swift!(fn _dictation_hud_prewarm());
swift!(fn _dictation_hud_event(json: &SRString) -> Bool);
swift!(fn _dictation_hud_meter(rms: f64));
swift!(fn _capture_dictation_target() -> SRString);
swift!(fn _dictation_no_text_field() -> Bool);
swift!(fn _insert_dictation_text(target: &SRString, text: &SRString) -> SRString);
swift!(fn _wait_for_dictation_paste_read(timeout: f64) -> Bool);
swift!(fn _press_dictation_return() -> SRString);
swift!(fn _press_dictation_shift_return() -> SRString);
swift!(fn _press_dictation_command_return() -> SRString);
swift!(fn _press_dictation_key(code: isize, command: Bool, count: isize) -> SRString);
swift!(fn _dictation_retype(erase: isize, text: &SRString, timeout: f64) -> isize);
swift!(fn _dictation_front_window(pid: isize) -> isize);
swift!(fn _dictation_bring_forward(pid: isize, window: isize));
swift!(fn _set_dictation_insertion(json: &SRString));
swift!(fn _dictation_field_facts() -> SRString);
swift!(fn _dictation_field_read(window: isize, deep: Bool) -> SRString);
swift!(fn _dictation_window_text(max: isize) -> SRString);
swift!(fn _dictation_browser_url() -> SRString);
swift!(fn _dictation_secure_input_holder() -> SRString);
swift!(fn _show_suggestion(text: &SRString, key: &SRString));

pub fn capture_target() -> Result<String, String> {
    let value = unsafe { _capture_dictation_target() }.to_string();
    value.strip_prefix("ok:").map(str::to_owned).ok_or(value)
}

/// Whether what has focus surely takes no text, such as a button or a file list; false when that
/// can't be told.
pub fn no_text_field() -> bool {
    swift_rs::autoreleasepool!({ unsafe { _dictation_no_text_field() } })
}

pub fn insert_text(target: &str, text: &str) -> Result<(), String> {
    let value = unsafe { _insert_dictation_text(&SRString::from(target), &SRString::from(text)) }
        .to_string();
    if value.is_empty() { Ok(()) } else { Err(value) }
}

/// Presses Return where the last [`insert_text`] went, only while that app and field still
/// have focus and it is not a secure field. Waits for the shortcut's keys to come up, so call it
/// off the main thread.
pub fn press_return() -> Result<(), String> {
    let value = unsafe { _press_dictation_return() }.to_string();
    if value.is_empty() { Ok(()) } else { Err(value) }
}

/// Presses Command+Return as [`press_return`] presses Return, for apps where Return only adds
/// a line.
pub fn press_command_return() -> Result<(), String> {
    let value = unsafe { _press_dictation_command_return() }.to_string();
    if value.is_empty() { Ok(()) } else { Err(value) }
}

/// Presses Shift+Return, a line break in a chat, as [`press_return`] presses Return; it leaves
/// the last insertion's field to the next line.
pub fn press_shift_return() -> Result<(), String> {
    let value = unsafe { _press_dictation_shift_return() }.to_string();
    if value.is_empty() { Ok(()) } else { Err(value) }
}

/// Presses the key with virtual key code `code`, with Command when `command`, `count` times where
/// focus is now, unless it is a secure field. Waits for the shortcut's keys to come up, so call
/// it off the main thread.
pub fn press_key(code: u16, command: bool, count: usize) -> Result<(), String> {
    let value = unsafe { _press_dictation_key(code as isize, command, count as isize) }.to_string();
    if value.is_empty() { Ok(()) } else { Err(value) }
}

/// How [`retype`] went; nothing was pressed unless it is `Done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retyped {
    Done,
    ModifierHeld,
    Refused,
}

/// Presses Backspace `erase` times and types `text` where focus is now, unless it is a secure
/// field. Waits up to `timeout` for held modifiers to come up, so call it off the main thread.
pub fn retype(erase: usize, text: &str, timeout: Duration) -> Retyped {
    let text = SRString::from(text);
    match unsafe { _dictation_retype(erase as isize, &text, timeout.as_secs_f64()) } {
        0 => Retyped::Done,
        1 => Retyped::ModifierHeld,
        _ => Retyped::Refused,
    }
}

/// How [`insert_text`] puts text in from now on, as JSON (`method`, `typeInTerminals`).
pub fn set_insertion_options(json: &str) {
    unsafe { _set_dictation_insertion(&SRString::from(json)) }
}

/// A number for the focused window of the app `pid`, the same one for as long as that window is
/// known; `None` when it has none or can't be asked.
pub fn front_window(pid: i32) -> Option<isize> {
    let window = swift_rs::autoreleasepool!({ unsafe { _dictation_front_window(pid as isize) } });
    (window != 0).then_some(window)
}

/// Asks through Accessibility for the app `pid` to come to the front, with `window`, one
/// [`front_window`] told, over its others.
pub fn bring_forward(pid: i32, window: Option<isize>) {
    swift_rs::autoreleasepool!({
        unsafe { _dictation_bring_forward(pid as isize, window.unwrap_or(0)) }
    })
}

/// Waits up to `timeout` for the app to read the text the last
/// [`insert_text`] pasted. True once it has, or when that insertion pasted
/// nothing. Call it off the main thread, where the read arrives.
pub fn wait_for_paste_read(timeout: Duration) -> bool {
    unsafe { _wait_for_dictation_paste_read(timeout.as_secs_f64()) }
}

/// The focused app, window and field as JSON (`bundleId`, `appName`, `title`, `secure`), or
/// `None` without Accessibility or a focused app.
pub fn field_facts() -> Option<String> {
    non_empty(swift_rs::autoreleasepool!({
        unsafe { _dictation_field_facts() }.to_string()
    }))
}

/// The focused text field around its selection, `window` UTF-16 units on each side, as JSON
/// (`length`, `start`, `before`, `selected`, `after`), or `None` when it can't be read. Secure
/// fields are never read. Without `deep`, apps whose text only paste reaches (web views,
/// Electron) are not asked.
pub fn field_read(window: usize, deep: bool) -> Option<String> {
    non_empty(swift_rs::autoreleasepool!({
        unsafe { _dictation_field_read(window as isize, deep) }.to_string()
    }))
}

/// The static text of the focused field's window, the newest `max_chars` characters.
pub fn window_text(max_chars: usize) -> Option<String> {
    non_empty(swift_rs::autoreleasepool!({
        unsafe { _dictation_window_text(max_chars as isize) }.to_string()
    }))
}

/// The address of the page the focused browser window shows, or `None` when it shows none or
/// can't be read.
pub fn browser_url() -> Option<String> {
    non_empty(swift_rs::autoreleasepool!({
        unsafe { _dictation_browser_url() }.to_string()
    }))
}

/// The name of the app holding Secure Keyboard Entry, which keeps an event tap from seeing keys,
/// or `None` while it is off or its owner is unknown.
pub fn secure_input_holder() -> Option<String> {
    non_empty(swift_rs::autoreleasepool!({
        unsafe { _dictation_secure_input_holder() }.to_string()
    }))
}

/// Shows an autocomplete suggestion at the caret, with the name of the key that takes it; an
/// empty `text` hides it.
pub fn show_suggestion(text: &str, key: &str) {
    unsafe { _show_suggestion(&SRString::from(text), &SRString::from(key)) };
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

/// Builds the HUD's panel and compiles its shader ahead of the first
/// dictation.
pub fn prewarm_hud() {
    unsafe { _dictation_hud_prewarm() }
}

/// Hands the HUD one event as JSON (`{"type": "started"}`, …). Returns
/// whether the HUD could take it; a `started` it can't show returns false.
pub fn hud_event(json: &str) -> bool {
    swift_rs::autoreleasepool!({
        let json = SRString::from(json);
        unsafe { _dictation_hud_event(&json) }
    })
}

/// The microphone's RMS for one captured buffer.
pub fn hud_meter(rms: f32) {
    unsafe { _dictation_hud_meter(f64::from(rms)) }
}
