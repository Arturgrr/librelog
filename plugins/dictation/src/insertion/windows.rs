use std::time::{Duration, Instant};

use windows::Win32::{
    System::{Com::*, Ole::*},
    UI::{Accessibility::*, Input::KeyboardAndMouse::*},
};

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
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
        return Err("Focus an editable text field before dictating.".into());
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
        return Err("Focus an editable text field before dictating.".into());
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

pub async fn capture() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| with_focused(|element| identity(&element)))
        .await
        .map_err(|e| e.to_string())?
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

/// The captured field is still the focused, editable one. Any UI
/// Automation failure counts as a change.
fn focused(target: &str) -> bool {
    with_focused(|element| identity(&element)).is_ok_and(|focused| focused == target)
}

fn modifiers_held() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

fn type_into(target: &str, text: &str) -> Result<(), String> {
    if text.encode_utf16().count() > MAX_TYPED_UNITS {
        return Err(TOO_LONG_TO_TYPE.into());
    }
    // Fail at once for a field that changed rather than after the key wait.
    if !focused(target) {
        return Err(FIELD_CHANGED.into());
    }
    let deadline = Instant::now() + KEYS_RELEASE_WAIT;
    while modifiers_held() {
        if Instant::now() >= deadline {
            return Err(KEYS_HELD.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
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

pub async fn press_return(target: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || return_into(&target))
        .await
        .map_err(|e| e.to_string())?
}

/// Return, only while the field the dictation was typed into still has focus. A modifier held
/// would make it Shift+Return (a new line) or another shortcut.
fn return_into(target: &str) -> Result<(), String> {
    let deadline = Instant::now() + KEYS_RELEASE_WAIT;
    while modifiers_held() {
        if Instant::now() >= deadline {
            return Err(KEYS_HELD.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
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

/// The text before the caret, or before the selection a dictation replaces, the last
/// [`super::field::FIELD_WINDOW`] characters of it. Only that is read: fitting needs nothing
/// else. A field with only a value says nothing of where its caret is, so it is read only when
/// empty, where the caret can only be at the start.
fn text_before_caret(element: &IUIAutomationElement) -> Option<super::field::FieldRead> {
    let window = super::field::FIELD_WINDOW;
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
        after: String::new(),
    })
}
