use std::time::{Duration, Instant};

use windows::Win32::{
    System::{Com::*, Ole::*},
    UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::GetForegroundWindow},
};

use arboard::SetExtWindows as _;

use super::output::{self, InsertMethod, InsertionOptions};
use super::terminal::{PasteKeys, is_remote_desktop, paste_keys};

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

const NO_FIELD: &str = "Focus an editable text field before dictating.";

/// Whether the focused element is one that text never goes into; false for a terminal, and where
/// UI Automation can't tell.
pub async fn no_text_field() -> bool {
    tauri::async_runtime::spawn_blocking(|| {
        window_target(&output::current()).is_none()
            && with_focused(|_| Ok(())).is_err_and(|reason| reason == NO_FIELD)
    })
    .await
    .unwrap_or(false)
}

fn with_focused<T>(
    work: impl FnOnce(IUIAutomationElement) -> Result<T, String>,
) -> Result<T, String> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(|e| e.to_string())?;
    let _com = Com;
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| e.to_string())?;
    let element = unsafe { automation.GetFocusedElement() }.map_err(|e| e.to_string())?;
    if unsafe { element.CurrentIsPassword() }
        .map_err(|e| e.to_string())?
        .as_bool()
    {
        return Err("Dictation is unavailable in password fields.".into());
    }
    let control = unsafe { element.CurrentControlType() }.map_err(|e| e.to_string())?;
    if ![
        UIA_EditControlTypeId,
        UIA_DocumentControlTypeId,
        UIA_ComboBoxControlTypeId,
    ]
    .contains(&control)
        || !unsafe { element.CurrentIsEnabled() }
            .map_err(|e| e.to_string())?
            .as_bool()
    {
        return Err(NO_FIELD.into());
    }
    let read_only = unsafe {
        if let Ok(value) = element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
            value.CurrentIsReadOnly().map(|value| value.as_bool())
        } else {
            element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .and_then(|text| text.DocumentRange())
                .and_then(|range| range.GetAttributeValue(UIA_IsReadOnlyAttributeId))
                .and_then(|value| windows::Win32::System::Variant::VariantToBoolean(&value))
                .map(|value| value.as_bool())
        }
    }.map_err(|_| "This field does not expose whether it is editable. Copy your last dictation from Settings > Dictation.".to_string())?;
    if read_only {
        return Err(NO_FIELD.into());
    }
    work(element)
}

fn identity(element: &IUIAutomationElement) -> Result<String, String> {
    unsafe {
        let array = element.GetRuntimeId().map_err(|e| e.to_string())?;
        let result = (|| -> windows::core::Result<Vec<i32>> {
            let lower = SafeArrayGetLBound(array, 1)?;
            let upper = SafeArrayGetUBound(array, 1)?;
            let mut values = Vec::new();
            for index in lower..=upper {
                let mut value = 0_i32;
                SafeArrayGetElement(array, &index, (&mut value as *mut i32).cast())?;
                values.push(value);
            }
            Ok(values)
        })();
        let _ = SafeArrayDestroy(array);
        let values = result.map_err(|e| e.to_string())?;
        if values.is_empty() {
            return Err("This text field does not expose an accessibility identity.".into());
        }
        serde_json::to_string(&values).map_err(|e| e.to_string())
    }
}

/// A terminal in front is pasted into, and named by its window and paste keys; anything else by
/// its focused field's UI Automation identity. An insertion method other than the automatic one
/// names the window in front instead, and how it takes the text.
pub async fn capture() -> Result<String, String> {
    let options = output::current();
    tauri::async_runtime::spawn_blocking(move || {
        window_target(&options).unwrap_or_else(|| with_focused(|element| identity(&element)))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn window_target(options: &InsertionOptions) -> Option<Result<String, String>> {
    let terminal = terminal_now();
    let typed = |keys| {
        Some(Typed {
            window: foreground_window()?,
            terminal: terminal.map(|terminal| terminal.keys),
            keys,
        })
    };
    let pasted = |keys| {
        Some(Terminal {
            window: foreground_window()?,
            keys,
        })
    };
    let remote_desktop = || {
        crate::target_app::frontmost_now()
            .and_then(|app| app.id)
            .is_some_and(|executable| is_remote_desktop(&executable))
    };
    let target = match options.method {
        InsertMethod::Auto if remote_desktop() => typed(true).map(Typed::target),
        InsertMethod::Auto if options.type_in_terminals => {
            terminal.and_then(|_| typed(false)).map(Typed::target)
        }
        InsertMethod::Auto => terminal.map(Terminal::target),
        InsertMethod::ControlV => pasted(PasteKeys::ControlV).map(Terminal::target),
        InsertMethod::ControlShiftV => pasted(PasteKeys::ControlShiftV).map(Terminal::target),
        InsertMethod::ShiftInsert => pasted(PasteKeys::ShiftInsert).map(Terminal::target),
        // Other apps are typed into as they are without a method chosen.
        InsertMethod::Type => terminal.and_then(|_| typed(false)).map(Typed::target),
        InsertMethod::Keys => typed(true).map(Typed::target),
    }?;
    // A terminal has no field to read; elsewhere a password field still refuses.
    if terminal.is_none() && password_focused() {
        return Some(Err(PASSWORD.into()));
    }
    Some(Ok(target))
}

const PASSWORD: &str = "Dictation is unavailable in password fields.";

/// Whether UI Automation says the focused element is a password field; an element it can't read
/// counts as not, as in an app that exposes none.
fn password_focused() -> bool {
    focused_element()
        .and_then(|(element, _automation, _com)| unsafe { element.CurrentIsPassword() }.ok())
        .is_some_and(|password| password.as_bool())
}

fn foreground_window() -> Option<isize> {
    let window = unsafe { GetForegroundWindow() };
    (!window.is_invalid()).then_some(window.0 as isize)
}

/// The window in front, typed into as keys in blocks: a terminal's (with the keys it pastes
/// with) or, for remote desktops, any app's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Typed {
    window: isize,
    terminal: Option<PasteKeys>,
    /// The keys of the keyboard layout rather than typed characters.
    keys: bool,
}

const TYPED_PREFIX: &str = "typed:";

impl Typed {
    fn target(self) -> String {
        format!(
            "{TYPED_PREFIX}{}:{}:{}",
            self.window,
            self.terminal.map_or("app", PasteKeys::name),
            if self.keys { "keys" } else { "characters" }
        )
    }

    fn parse(target: &str) -> Option<Self> {
        let mut parts = target.strip_prefix(TYPED_PREFIX)?.split(':');
        let window = parts.next()?.parse().ok()?;
        let terminal = match parts.next()? {
            "app" => None,
            keys => Some(PasteKeys::from_name(keys)?),
        };
        let keys = match parts.next()? {
            "keys" => true,
            "characters" => false,
            _ => return None,
        };
        Some(Self {
            window,
            terminal,
            keys,
        })
    }
}

/// The terminal window in front, and the keys it pastes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Terminal {
    window: isize,
    keys: PasteKeys,
}

const TERMINAL_PREFIX: &str = "terminal:";

impl Terminal {
    fn target(self) -> String {
        format!("{TERMINAL_PREFIX}{}:{}", self.window, self.keys.name())
    }

    fn parse(target: &str) -> Option<Self> {
        let (window, keys) = target.strip_prefix(TERMINAL_PREFIX)?.split_once(':')?;
        Some(Self {
            window: window.parse().ok()?,
            keys: PasteKeys::from_name(keys)?,
        })
    }
}

fn terminal_now() -> Option<Terminal> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    let keys = paste_keys(&crate::target_app::frontmost_now()?.id?)?;
    Some(Terminal {
        window: window.0 as isize,
        keys,
    })
}

/// How long typing waits for the shortcut's modifier keys to be released.
const KEYS_RELEASE_WAIT: Duration = Duration::from_secs(2);
const FIELD_CHANGED: &str =
    "The focused text field changed. Copy your last dictation from Settings > Dictation.";
const KEYS_HELD: &str = "Release the shortcut keys before inserting text. Copy your last dictation from Settings > Dictation.";
/// Nothing reached the field.
const BLOCKED: &str = "Windows blocked the dictation, so nothing was inserted. Elevated apps may block text insertion. Copy your last dictation from Settings > Dictation.";
/// Windows types every character as two key events, which a field takes a while to read; past
/// this many UTF-16 units it would be busy for longer than anyone waits.
const MAX_TYPED_UNITS: usize = 100_000;
const TOO_LONG_TO_TYPE: &str =
    "This dictation is too long to type. Copy your last dictation from Settings > Dictation.";
/// Part of the text may be in the field.
const PARTLY_TYPED: &str = "Windows could not insert the entire dictation. Check the field before copying your last dictation from Settings > Dictation. Elevated apps may block text insertion.";

pub async fn insert(target: String, text: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || type_into(&target, &text))
        .await
        .map_err(|e| e.to_string())?
}

/// The captured field is still the focused, editable one, or the captured terminal window is still
/// in front. Any UI Automation failure counts as a change.
fn focused(target: &str) -> bool {
    if let Some(terminal) = Terminal::parse(target) {
        return foreground_window() == Some(terminal.window);
    }
    if let Some(typed) = Typed::parse(target) {
        return foreground_window() == Some(typed.window);
    }
    with_focused(|element| identity(&element)).is_ok_and(|focused| focused == target)
}

fn modifiers_held() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

fn wait_for_release() -> Result<(), String> {
    let deadline = Instant::now() + KEYS_RELEASE_WAIT;
    while modifiers_held() {
        if Instant::now() >= deadline {
            return Err(KEYS_HELD.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// How long the terminal has to read the clipboard before the text that was on it goes back.
const PASTE_SETTLE: Duration = Duration::from_millis(500);

/// Puts `text` on the clipboard, presses the terminal's paste keys, and puts the text that was on
/// the clipboard back unless something else was copied meanwhile.
fn paste_into(terminal: Terminal, text: &str) -> Result<(), String> {
    if foreground_window() != Some(terminal.window) {
        return Err(FIELD_CHANGED.into());
    }
    wait_for_release()?;
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let previous = clipboard.get_text().ok();
    clipboard
        .set()
        .exclude_from_history()
        .text(text)
        .map_err(|e| e.to_string())?;
    if modifiers_held() || foreground_window() != Some(terminal.window) {
        restore(&mut clipboard, text, previous);
        return Err(if modifiers_held() {
            KEYS_HELD
        } else {
            FIELD_CHANGED
        }
        .into());
    }
    let (modifiers, key): (&[VIRTUAL_KEY], VIRTUAL_KEY) = match terminal.keys {
        PasteKeys::ControlV => (&[VK_CONTROL], VK_V),
        PasteKeys::ControlShiftV => (&[VK_CONTROL, VK_SHIFT], VK_V),
        PasteKeys::ShiftInsert => (&[VK_SHIFT], VK_INSERT),
    };
    let sent = press_chord(modifiers, key);
    std::thread::sleep(PASTE_SETTLE);
    restore(&mut clipboard, text, previous);
    if sent { Ok(()) } else { Err(BLOCKED.into()) }
}

fn restore(clipboard: &mut arboard::Clipboard, pasted: &str, previous: Option<String>) {
    if let Some(previous) = previous
        && clipboard.get_text().is_ok_and(|now| now == pasted)
    {
        let _ = clipboard.set_text(previous);
    }
}

/// Presses `modifiers` and `key` together, then releases them in reverse order. True when Windows
/// took every key event; a key left down is released anyway.
fn press_chord(modifiers: &[VIRTUAL_KEY], key: VIRTUAL_KEY) -> bool {
    let event = |key: VIRTUAL_KEY, up: bool| {
        let extended = if [VK_INSERT, VK_NEXT, VK_PRIOR, VK_LEFT].contains(&key) {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    wScan: unsafe { MapVirtualKeyW(u32::from(key.0), MAPVK_VK_TO_VSC) } as u16,
                    dwFlags: if up {
                        extended | KEYEVENTF_KEYUP
                    } else {
                        extended
                    },
                    ..Default::default()
                },
            },
        }
    };
    let downs: Vec<INPUT> = modifiers
        .iter()
        .chain(std::iter::once(&key))
        .map(|key| event(*key, false))
        .collect();
    let ups: Vec<INPUT> = std::iter::once(&key)
        .chain(modifiers.iter().rev())
        .map(|key| event(*key, true))
        .collect();
    let size = std::mem::size_of::<INPUT>() as i32;
    let down = unsafe { SendInput(&downs, size) } as usize;
    let up = unsafe { SendInput(&ups, size) } as usize;
    down == downs.len() && up == ups.len()
}

fn type_into(target: &str, text: &str) -> Result<(), String> {
    if let Some(terminal) = Terminal::parse(target) {
        return paste_into(terminal, text);
    }
    if let Some(typed) = Typed::parse(target) {
        return type_in_blocks(typed, text);
    }
    if text.encode_utf16().count() > MAX_TYPED_UNITS {
        return Err(TOO_LONG_TO_TYPE.into());
    }
    // Fail at once for a field that changed rather than after the key wait.
    if !focused(target) {
        return Err(FIELD_CHANGED.into());
    }
    wait_for_release()?;
    let inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|unit| {
            [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wScan: unit,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            })
        })
        .collect();
    // Typed keys combine with a modifier pressed since the wait, and focus
    // may have moved during it.
    if modifiers_held() {
        return Err(KEYS_HELD.into());
    }
    if !focused(target) {
        return Err(FIELD_CHANGED.into());
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    match sent {
        sent if sent == inputs.len() => Ok(()),
        // Elevated apps refuse synthesized input from a normal process.
        0 => Err(BLOCKED.into()),
        _ => Err(PARTLY_TYPED.into()),
    }
}

/// Types `text` into `typed`'s window in blocks, with a pause between them so a terminal reads
/// each apart, while that window stays in front. Return in a shell runs the line, so a terminal
/// gets text that breaks lines pasted.
fn type_in_blocks(typed: Typed, text: &str) -> Result<(), String> {
    if let Some(keys) = typed.terminal
        && output::has_line_break(text)
    {
        return paste_into(
            Terminal {
                window: typed.window,
                keys,
            },
            text,
        );
    }
    if text.encode_utf16().count() > MAX_TYPED_UNITS {
        return Err(TOO_LONG_TO_TYPE.into());
    }
    wait_for_release()?;
    for (index, block) in output::blocks(text).iter().enumerate() {
        if index > 0 {
            std::thread::sleep(output::BLOCK_PAUSE);
        }
        let changed = if modifiers_held() {
            Some(KEYS_HELD)
        } else if foreground_window() != Some(typed.window) {
            Some(FIELD_CHANGED)
        } else {
            None
        };
        if let Some(reason) = changed {
            return Err(if index == 0 { reason } else { PARTLY_TYPED }.into());
        }
        let inputs = block_inputs(block, typed.keys);
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
        if sent != inputs.len() {
            return Err(if index == 0 && sent == 0 {
                BLOCKED
            } else {
                PARTLY_TYPED
            }
            .into());
        }
    }
    Ok(())
}

/// The key events that type `block`: a line break as Return, and with `keys` each character as
/// the key (and Shift, Control or Alt) that types it on the active layout, which remote desktops
/// pass on; a character no key types, and every one without `keys`, as itself.
fn block_inputs(block: &str, keys: bool) -> Vec<INPUT> {
    let key = |vk: VIRTUAL_KEY, up: bool| {
        let scan = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) } as u16;
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    ..Default::default()
                },
            },
        }
    };
    let unicode = |unit: u16| {
        [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wScan: unit,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        })
    };
    let (cr, lf) = (u16::from(b'\r'), u16::from(b'\n'));
    let mut inputs = Vec::new();
    let mut units = block.encode_utf16().peekable();
    while let Some(unit) = units.next() {
        if unit == cr || unit == lf {
            if unit == cr && units.peek() == Some(&lf) {
                units.next();
            }
            inputs.extend([key(VK_RETURN, false), key(VK_RETURN, true)]);
            continue;
        }
        let scan = if keys {
            unsafe { VkKeyScanW(unit) }
        } else {
            -1
        };
        if scan == -1 {
            inputs.extend(unicode(unit));
            continue;
        }
        let vk = VIRTUAL_KEY((scan & 0xff) as u16);
        let modifiers: Vec<VIRTUAL_KEY> = [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)]
            .into_iter()
            .filter(|(bit, _)| (scan >> 8) & bit != 0)
            .map(|(_, modifier)| modifier)
            .collect();
        inputs.extend(modifiers.iter().map(|modifier| key(*modifier, false)));
        inputs.extend([key(vk, false), key(vk, true)]);
        inputs.extend(modifiers.iter().rev().map(|modifier| key(*modifier, true)));
    }
    inputs
}

pub async fn press_return(target: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || return_into(&target))
        .await
        .map_err(|e| e.to_string())?
}

/// Control+Return, which sends where Return only adds a line, as [`return_into`] presses Return.
pub async fn press_control_return(target: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        wait_for_release()?;
        if !focused(&target) {
            return Err(FIELD_CHANGED.to_string());
        }
        if press_chord(&[VK_CONTROL], VK_RETURN) {
            Ok(())
        } else {
            Err("Windows did not take Control+Return".to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Presses `key` `count` times where focus is now, once the shortcut's keys are up.
pub async fn press_edit_key(key: super::EditKey, count: usize) -> Result<(), String> {
    let (modifiers, vk): (&'static [VIRTUAL_KEY], VIRTUAL_KEY) = match key {
        super::EditKey::Backspace => (&[], VK_BACK),
        super::EditKey::PageDown => (&[], VK_NEXT),
        super::EditKey::PageUp => (&[], VK_PRIOR),
        super::EditKey::Back => (&[VK_MENU], VK_LEFT),
    };
    tauri::async_runtime::spawn_blocking(move || {
        wait_for_release()?;
        for _ in 0..count {
            if !press_chord(modifiers, vk) {
                return Err("Windows did not take the key".to_string());
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Shift+Return, a line break in a chat, as [`return_into`] presses Return.
pub async fn press_shift_return(target: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        wait_for_release()?;
        if !focused(&target) {
            return Err(FIELD_CHANGED.to_string());
        }
        if press_chord(&[VK_SHIFT], VK_RETURN) {
            Ok(())
        } else {
            Err("Windows did not take Shift+Return".to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Return, only while the field the dictation was typed into still has focus. A modifier held
/// would make it Shift+Return (a new line) or another shortcut.
fn return_into(target: &str) -> Result<(), String> {
    wait_for_release()?;
    if !focused(target) {
        return Err(FIELD_CHANGED.into());
    }
    let scan = unsafe { MapVirtualKeyW(u32::from(VK_RETURN.0), MAPVK_VK_TO_VSC) } as u16;
    let inputs = [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP].map(|flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_RETURN,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == 1 {
        // A key left down would repeat.
        unsafe { SendInput(&inputs[1..], std::mem::size_of::<INPUT>() as i32) };
    }
    if sent == inputs.len() {
        Ok(())
    } else {
        // Elevated apps refuse synthesized input from a normal process.
        Err(format!("Windows accepted {sent} of 2 Return key events"))
    }
}

/// How long a read of the focused field may take: an app that doesn't answer is fitted to
/// nothing, as one that can't be read.
const READ_TIMEOUT: Duration = Duration::from_millis(300);

/// The focused field, read for fitting a dictation to the text before its caret. Its facts and
/// its text come from one read of one element, so the text is never another field's than the
/// one the privacy decision was made on, and it is read only where that decision allows.
pub struct FocusedField {
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
    text: std::sync::Mutex<Option<super::field::FieldRead>>,
}

impl FocusedField {
    pub fn new(exclusions: Option<anlg_dictation_core::context::ContextExclusions>) -> Self {
        Self {
            exclusions,
            text: std::sync::Mutex::new(None),
        }
    }
}

impl super::field::FieldSource for FocusedField {
    async fn facts(&self) -> Option<anlg_dictation_core::context::WindowFacts> {
        let exclusions = self.exclusions.clone();
        let (facts, text) = bounded(move || read_focused(exclusions.as_ref())).await?;
        if let Ok(mut slot) = self.text.lock() {
            *slot = text;
        }
        Some(facts)
    }

    /// Only what was read with the facts: a field is never read apart from its own facts.
    async fn read(&self, _deep: bool) -> Option<super::field::FieldRead> {
        self.text.lock().ok()?.take()
    }

    async fn window_text(&self, _max_chars: usize) -> Option<String> {
        None
    }
}

/// Where the caret is, from the letter before it: UI Automation gives an empty range no box.
pub(crate) async fn caret_box() -> Option<super::CaretBox> {
    bounded(|| {
        let (element, _automation, _com) = focused_element()?;
        unsafe {
            let text = element
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            let selection = text.GetSelection().ok()?.GetElement(0).ok()?;
            let letter = selection.Clone().ok()?;
            letter
                .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)
                .ok()?;
            let boxes = letter.GetBoundingRectangles().ok()?;
            // Doubles in fours: left, top, width and height.
            let mut data = std::ptr::null_mut::<f64>();
            SafeArrayAccessData(boxes, (&raw mut data).cast()).ok()?;
            let count = (*boxes).rgsabound[0].cElements as usize;
            let last = (count >= 4).then(|| {
                let values = std::slice::from_raw_parts(data, count);
                let last = &values[count / 4 * 4 - 4..];
                super::CaretBox {
                    x: (last[0] + last[2]) as i32,
                    y: last[1] as i32,
                    height: last[3] as i32,
                }
            });
            let _ = SafeArrayUnaccessData(boxes);
            let _ = SafeArrayDestroy(boxes);
            last
        }
    })
    .await
}

async fn bounded<T: Send + 'static>(
    read: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    let task = tauri::async_runtime::spawn_blocking(read);
    tokio::time::timeout(READ_TIMEOUT, task).await.ok()?.ok()?
}

/// The focused element's facts, and the text before its caret where they allow reading it.
fn read_focused(
    exclusions: Option<&anlg_dictation_core::context::ContextExclusions>,
) -> Option<(
    anlg_dictation_core::context::WindowFacts,
    Option<super::field::FieldRead>,
)> {
    let (element, _automation, _com) = focused_element()?;
    let facts = field_facts(&element)?;
    let text = anlg_dictation_core::context::may_read_for_fitting(&facts, exclusions)
        .then(|| text_before_caret(&element))
        .flatten();
    Some((facts, text))
}

/// UI Automation's focused element, held with the COM apartment it was read in, which outlives
/// it.
fn focused_element() -> Option<(IUIAutomationElement, IUIAutomation, Com)> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.ok()?;
    let com = Com;
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()?;
    if let Ok(timed) = windows::core::Interface::cast::<IUIAutomation2>(&automation) {
        let ms = READ_TIMEOUT.as_millis() as u32;
        unsafe {
            let _ = timed.SetConnectionTimeout(ms);
            let _ = timed.SetTransactionTimeout(ms);
        }
    }
    let element = unsafe { automation.GetFocusedElement() }.ok()?;
    Some((element, automation, com))
}

/// The app, window and field, read before any text: the executable stands in for a bundle id.
fn field_facts(
    element: &IUIAutomationElement,
) -> Option<anlg_dictation_core::context::WindowFacts> {
    let secure = unsafe { element.CurrentIsPassword() }.ok()?.as_bool();
    let app = crate::target_app::frontmost_now()?;
    let bundle_id = app.id.map(|id| id.to_lowercase());
    // UI Automation can't tell a private browser window from another, so a browser's is
    // unknown, which denies the read; other apps have no private windows.
    let browser = bundle_id
        .as_deref()
        .is_some_and(anlg_dictation_core::context::is_browser);
    Some(anlg_dictation_core::context::WindowFacts {
        bundle_id,
        app_name: Some(app.name),
        title: foreground_title(),
        secure_field: Some(secure),
        private_window: (!browser).then_some(false),
        browser_host: None,
    })
}

pub(crate) fn foreground_title() -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    let mut buffer = [0_u16; 512];
    let length = unsafe { GetWindowTextW(GetForegroundWindow(), &mut buffer) };
    let title = String::from_utf16_lossy(&buffer[..usize::try_from(length).ok()?]);
    Some(title).filter(|title| !title.trim().is_empty())
}

/// A UI Automation read of a browser's page left blocked by a hung provider: no second one starts
/// while it waits, so blocked threads never pile up one per dictation.
static PAGE_READ_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The address of the page the browser in front shows: the first Document element's value, which
/// Chromium browsers and Firefox set to the page's address in every language. Adapted from Hex
/// at 96d8ed31 (`src/windows/context.rs`), MIT, Copyright (c) 2026 Christopher Langton.
pub(crate) async fn foreground_page_url() -> Option<String> {
    use std::sync::atomic::Ordering;
    if PAGE_READ_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        return None;
    }
    bounded(|| {
        let url = page_url();
        PAGE_READ_IN_FLIGHT.store(false, Ordering::Release);
        url
    })
    .await
}

fn page_url() -> Option<String> {
    use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.ok()?;
    let _com = Com;
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    let root = unsafe { automation.ElementFromHandle(window) }.ok()?;
    // VT_I4 owns nothing, so the ManuallyDrop payload never needs dropping.
    let document = VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 {
                    lVal: UIA_DocumentControlTypeId.0,
                },
            }),
        },
    };
    let condition =
        unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &document) }.ok()?;
    // Searched in order and stopped at the first, so a page's own content is never walked.
    let element = unsafe { root.FindFirst(TreeScope_Descendants, &condition) }.ok()?;
    let pattern =
        unsafe { element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
            .ok()?;
    let value = unsafe { pattern.CurrentValue() }.ok()?.to_string();
    (value.starts_with("https://") || value.starts_with("http://")).then_some(value)
}

/// How much of the field after the caret fitting reads: enough to see how the sentence goes on.
const AFTER_CARET: usize = 40;

/// The text before the caret, or before the selection a dictation replaces, the last
/// [`super::field::FIELD_WINDOW`] characters of it, and the first characters after it. Only that
/// is read: fitting needs nothing else. A field with only a value says nothing of where its
/// caret is, so it is read only when empty, where the caret can only be at the start.
fn text_before_caret(element: &IUIAutomationElement) -> Option<super::field::FieldRead> {
    let window = super::field::FIELD_WINDOW;
    let mut after = String::new();
    let before = unsafe {
        match element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
            Ok(text) => {
                let ranges = text.GetSelection().ok()?;
                if ranges.Length().ok()? < 1 {
                    return None;
                }
                let selection = ranges.GetElement(0).ok()?;
                let before = selection.Clone().ok()?;
                before
                    .MoveEndpointByUnit(
                        TextPatternRangeEndpoint_Start,
                        TextUnit_Character,
                        -(window as i32),
                    )
                    .ok()?;
                before
                    .MoveEndpointByRange(
                        TextPatternRangeEndpoint_End,
                        &selection,
                        TextPatternRangeEndpoint_Start,
                    )
                    .ok()?;
                // Only fitting reads it, so a field that can't say is fitted to what is before.
                let following = || -> Option<String> {
                    let range = selection.Clone().ok()?;
                    range
                        .MoveEndpointByRange(
                            TextPatternRangeEndpoint_Start,
                            &selection,
                            TextPatternRangeEndpoint_End,
                        )
                        .ok()?;
                    range
                        .MoveEndpointByUnit(
                            TextPatternRangeEndpoint_End,
                            TextUnit_Character,
                            AFTER_CARET as i32,
                        )
                        .ok()?;
                    Some(range.GetText(2 * AFTER_CARET as i32).ok()?.to_string())
                };
                after = following().unwrap_or_default();
                before.GetText(2 * window as i32).ok()?.to_string()
            }
            Err(_) => {
                let value = element
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()?;
                if !value.CurrentValue().ok()?.is_empty() {
                    return None;
                }
                String::new()
            }
        }
    };
    let chars: Vec<char> = before.chars().collect();
    let before: String = chars[chars.len().saturating_sub(window)..].iter().collect();
    let length = before.chars().count();
    Some(super::field::FieldRead {
        length,
        start: length,
        before,
        selected: String::new(),
        after: after.chars().take(AFTER_CARET).collect(),
        single_line: false,
    })
}
