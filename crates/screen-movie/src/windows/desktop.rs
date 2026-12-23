use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SM_SWAPBUTTON, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, PWSTR};

use crate::Rect;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    /// The `HMONITOR`.
    pub handle: isize,
    pub bounds: Rect,
    /// Without the taskbar.
    pub work: Rect,
    pub scale: f64,
}

/// A window a person could mean, from the front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopWindow {
    /// What is drawn of it, without its shadow.
    pub bounds: Rect,
    pub title: String,
    pub pid: u32,
    /// Its executable, such as `chrome.exe`.
    pub executable: Option<String>,
}

fn rect(rect: RECT) -> Rect {
    Rect {
        x: rect.left,
        y: rect.top,
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
    }
}

fn describe(handle: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
        return None;
    }
    let (mut dpi, mut other) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut other) };
    Some(Monitor {
        handle: handle.0 as isize,
        bounds: rect(info.rcMonitor),
        work: rect(info.rcWork),
        scale: f64::from(dpi) / 96.0,
    })
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(handle: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut Vec<Monitor>) };
        found.extend(describe(handle));
        TRUE
    }
    let mut found: Vec<Monitor> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut found as isize)) };
    found
}

/// The monitor at a point, or the one nearest to it.
pub fn monitor_at(x: i32, y: i32) -> Option<Monitor> {
    describe(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

/// The monitor that shows most of `bounds`.
pub fn monitor_of(bounds: Rect) -> Option<Monitor> {
    monitors().into_iter().max_by_key(|monitor| {
        bounds
            .within(monitor.bounds)
            .map_or(0, |shown| u64::from(shown.width) * u64::from(shown.height))
    })
}

fn executable(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // Closes the handle when dropped.
    let process = unsafe { windows::core::Owned::new(process) };
    let mut path = [0_u16; 1024];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    let path = String::from_utf16_lossy(&path[..length as usize]);
    path.rsplit('\\').next().map(str::to_owned)
}

fn window(handle: HWND) -> Option<TopWindow> {
    unsafe {
        if !IsWindowVisible(handle).as_bool() || IsIconic(handle).as_bool() {
            return None;
        }
        let style = GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32;
        if style & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0) != 0 {
            return None;
        }
        // A window of a suspended app or another virtual desktop is visible but cloaked.
        let mut cloaked = 0_u32;
        let _ = DwmGetWindowAttribute(
            handle,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        let mut bounds = RECT::default();
        DwmGetWindowAttribute(
            handle,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut bounds).cast(),
            size_of::<RECT>() as u32,
        )
        .ok()?;
        let bounds = rect(bounds);
        if cloaked != 0 || bounds.width == 0 || bounds.height == 0 {
            return None;
        }
        let mut title = [0_u16; 512];
        let length = GetWindowTextW(handle, &mut title).max(0) as usize;
        let mut pid = 0;
        GetWindowThreadProcessId(handle, Some(&mut pid));
        Some(TopWindow {
            bounds,
            title: String::from_utf16_lossy(&title[..length]),
            pid,
            executable: executable(pid),
        })
    }
}

/// The windows on screen of other apps, from the front.
pub fn windows_in_front() -> Vec<TopWindow> {
    unsafe extern "system" fn add(handle: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut Vec<TopWindow>) };
        found.extend(window(handle).filter(|window| window.pid != std::process::id()));
        TRUE
    }
    let mut found: Vec<TopWindow> = Vec::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut found as isize)) };
    found
}

/// The pointer and what is held with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    pub x: i32,
    pub y: i32,
    pub primary: bool,
    pub secondary: bool,
    pub control: bool,
    /// Another modifier or a key is held too.
    pub others: bool,
}

/// Where the pointer is; which key is held beside Control is never told, only that one is.
pub fn pointer() -> Option<Pointer> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok()?;
    let held = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    // A left-handed mouse swaps the buttons Windows reports here.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (left, right) = (held(VK_LBUTTON.0), held(VK_RBUTTON.0));
    let (primary, secondary) = if swapped {
        (right, left)
    } else {
        (left, right)
    };
    let control = held(VK_CONTROL.0);
    let others = control
        && (held(VK_SHIFT.0)
            || held(VK_MENU.0)
            || held(VK_LWIN.0)
            || held(VK_RWIN.0)
            // Backspace to the OEM keys, without the modifiers' own left and right codes.
            || (0x08..=0xFE_u16)
                .filter(|key| !(0x10..=0x12).contains(key) && !(0xA0..=0xA5).contains(key))
                .any(held));
    Some(Pointer {
        x: at.x,
        y: at.y,
        primary,
        secondary,
        control,
        others,
    })
}
