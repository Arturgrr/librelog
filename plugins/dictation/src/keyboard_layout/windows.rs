//! Keyboard layouts (HKLs). Windows keeps a layout per thread, so the one in
//! use is the keyboard-focused window's.

use windows::Win32::Foundation::HWND;
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
};
use windows::core::PCWSTR;

use super::{KeyboardLayout, KeyboardLayoutSupport, KeyboardLayouts, Watch, source_from_window};

const LOCALE_NAME_MAX_LENGTH: usize = 85;

fn bits(layout: HKL) -> u32 {
    // x64 sign-extends the 32 bits.
    layout.0 as usize as u32
}

/// The keyboard-focused window's layout; `None` while one of Librelog's own
/// windows has the focus, without a window (the lock screen), or for a
/// console that reports none.
fn current() -> Option<String> {
    // SAFETY: plain Win32 queries; a window destroyed since it was read
    // reports no thread and no process.
    unsafe {
        let window = focused_window()?;
        let mut process_id = 0;
        let thread = GetWindowThreadProcessId(window, Some(&mut process_id));
        // `GetKeyboardLayout(0)` would answer for this thread.
        if thread == 0 {
            return None;
        }
        source_from_window(
            process_id,
            GetCurrentProcessId(),
            bits(GetKeyboardLayout(thread)),
        )
    }
}

/// The foreground thread's focused window, else its active one, else the
/// foreground window: `GetGUIThreadInfo` fails for a thread out of reach.
fn focused_window() -> Option<HWND> {
    let present = |window: HWND| (!window.is_invalid()).then_some(window);
    // SAFETY: the struct is sized as the call expects.
    unsafe {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(0, &mut info).is_ok()
            && let Some(window) = present(info.hwndFocus).or_else(|| present(info.hwndActive))
        {
            return Some(window);
        }
        present(GetForegroundWindow())
    }
}

/// The layouts in the user's language bar, named for their language; two
/// layouts of one language also show their ID.
fn enabled() -> Vec<KeyboardLayout> {
    // SAFETY: the first call sizes the buffer the second fills.
    let layouts = unsafe {
        let count = GetKeyboardLayoutList(None);
        let mut layouts = vec![HKL::default(); count.max(0) as usize];
        let filled = GetKeyboardLayoutList(Some(&mut layouts[..]));
        layouts.truncate(filled.max(0) as usize);
        layouts
    };
    let named: Vec<(String, Option<String>)> = layouts
        .into_iter()
        .map(|layout| {
            let bits = bits(layout);
            let name = locale_name(bits & 0xFFFF).and_then(|locale| display_name(&locale));
            (format!("{bits:08X}"), name)
        })
        .collect();
    let mut layouts: Vec<KeyboardLayout> = named
        .iter()
        .map(|(id, name)| {
            let shared = named
                .iter()
                .filter(|(_, other)| other.is_some() && other == name)
                .count()
                > 1;
            KeyboardLayout {
                id: id.clone(),
                name: match name {
                    Some(name) if shared => format!("{name} ({id})"),
                    Some(name) => name.clone(),
                    None => id.clone(),
                },
            }
        })
        .collect();
    layouts.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    layouts.dedup_by(|a, b| a.id == b.id);
    layouts
}

/// BCP 47 for a language ID, `pt-BR`.
fn locale_name(language: u32) -> Option<String> {
    let mut buffer = [0u16; LOCALE_NAME_MAX_LENGTH];
    // SAFETY: the call writes at most the buffer's length.
    let length = unsafe { LCIDToLocaleName(language, Some(&mut buffer[..]), 0) };
    wide(&buffer, length)
}

/// The locale's name in the display language, `Portuguese (Brazil)`.
fn display_name(locale: &str) -> Option<String> {
    let locale: Vec<u16> = locale.encode_utf16().chain([0]).collect();
    let mut buffer = [0u16; 256];
    // SAFETY: `locale` is NUL-terminated and outlives the call.
    let length = unsafe {
        GetLocaleInfoEx(
            PCWSTR(locale.as_ptr()),
            LOCALE_SLOCALIZEDDISPLAYNAME,
            Some(&mut buffer[..]),
        )
    };
    wide(&buffer, length)
}

/// A written length that counts the NUL.
fn wide(buffer: &[u16], length: i32) -> Option<String> {
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    let text = String::from_utf16_lossy(buffer.get(..length)?);
    (!text.is_empty()).then_some(text)
}

pub(super) async fn layouts<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
) -> Result<KeyboardLayouts, String> {
    tauri::async_runtime::spawn_blocking(|| KeyboardLayouts {
        support: KeyboardLayoutSupport::Supported,
        layouts: enabled(),
        current: current(),
    })
    .await
    .map_err(|error| error.to_string())
}

pub(super) fn watch<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    emit: impl Fn(String) + Send + 'static,
) -> Result<Watch, String> {
    Ok(super::poll(|| Some(current()), emit))
}
