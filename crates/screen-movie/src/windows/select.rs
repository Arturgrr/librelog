//! Choosing what to record: the monitor's frozen picture, dimmed, over the monitor itself, to drag
//! an area on or click a window of. A plain Win32 window on the calling thread, so it is up at once
//! and works whatever the app's own windows are doing.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FillRect, FrameRect, HBITMAP, HBRUSH, HDC,
    HGDIOBJ, InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    IDC_CROSS, LoadCursorW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOW,
    SetForegroundWindow, ShowWindow, TranslateMessage, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::w;

use super::{Grabber, Media, Monitor, TopWindow};
use crate::{Error, Rect};

const WITHIN: Duration = Duration::from_secs(5 * 60);
/// A drag shorter than this is a click.
const CLICK: u32 = 6;
const SMALLEST: u32 = 16;
const WHITE: COLORREF = COLORREF(0x00FF_FFFF);
const PLATE: COLORREF = COLORREF(0x0020_2020);

pub struct Choices {
    pub monitor: Monitor,
    /// Windows that can be picked, from the front; bounds on the desktop.
    pub windows: Vec<TopWindow>,
    /// Starts by picking a window rather than an area.
    pub window_first: bool,
    pub area_hint: String,
    pub window_hint: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// In the monitor's own pixels.
    Area(Rect),
    /// The window, and the part of it on the monitor, in the monitor's own pixels.
    Window(TopWindow, Rect),
    Whole,
    Cancelled,
}

/// A picture GDI can copy from.
struct Bitmap {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
}

impl Bitmap {
    fn new(picture: &[u8], (width, height): (u32, u32)) -> Result<Self, Error> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // From the top.
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            std::ptr::copy_nonoverlapping(picture.as_ptr(), bits.cast::<u8>(), picture.len());
            let dc = CreateCompatibleDC(None);
            let before = SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, before })
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

struct Selector {
    choices: Choices,
    bright: Bitmap,
    dim: Bitmap,
    back: Bitmap,
    picking_window: bool,
    from: Option<(i32, i32)>,
    pointer: (i32, i32),
    choice: Option<Choice>,
}

impl Selector {
    /// The window under the pointer, with what of it is on this monitor.
    fn hovered(&self) -> Option<(&TopWindow, Rect)> {
        let bounds = self.choices.monitor.bounds;
        let (x, y) = (self.pointer.0 + bounds.x, self.pointer.1 + bounds.y);
        let window = self
            .choices
            .windows
            .iter()
            .find(|window| window.bounds.contains(x, y))?;
        let shown = window.bounds.within(bounds)?;
        let local = Rect {
            x: shown.x - bounds.x,
            y: shown.y - bounds.y,
            ..shown
        };
        Some((window, local))
    }

    fn drawn(&self) -> Option<Rect> {
        let (from, to) = (self.from?, self.pointer);
        let bounds = self.choices.monitor.bounds;
        Rect {
            x: from.0.min(to.0),
            y: from.1.min(to.1),
            width: from.0.abs_diff(to.0),
            height: from.1.abs_diff(to.1),
        }
        .within(Rect {
            x: 0,
            y: 0,
            ..bounds
        })
    }

    fn released(&mut self) {
        if self.picking_window {
            let picked = self
                .hovered()
                .map(|(window, part)| Choice::Window(window.clone(), part));
            self.choice = picked;
            return;
        }
        let drawn = self.drawn();
        if self.from.take().is_none() {
            return;
        }
        // A click, or an area nobody meant, starts over.
        if let Some(area) = drawn
            && (area.width >= CLICK || area.height >= CLICK)
            && area.width >= SMALLEST
            && area.height >= SMALLEST
        {
            self.choice = Some(Choice::Area(area));
        }
    }

    fn paint(&self, to: HDC) {
        let Rect { width, height, .. } = self.choices.monitor.bounds;
        let (width, height) = (width as i32, height as i32);
        let back = self.back.dc;
        let shown = if self.picking_window {
            self.hovered().map(|(_, part)| part)
        } else {
            self.drawn()
        };
        unsafe {
            let _ = BitBlt(back, 0, 0, width, height, Some(self.dim.dc), 0, 0, SRCCOPY);
            if let Some(part) = shown {
                let (w, h) = (part.width as i32, part.height as i32);
                let _ = BitBlt(
                    back,
                    part.x,
                    part.y,
                    w,
                    h,
                    Some(self.bright.dc),
                    part.x,
                    part.y,
                    SRCCOPY,
                );
                let edge = CreateSolidBrush(WHITE);
                let outline = RECT {
                    left: part.x - 1,
                    top: part.y - 1,
                    right: part.x + w + 1,
                    bottom: part.y + h + 1,
                };
                FrameRect(back, &outline, edge);
                let _ = DeleteObject(edge.into());
            }
            self.hint(back, width);
            let _ = BitBlt(to, 0, 0, width, height, Some(back), 0, 0, SRCCOPY);
        }
    }

    unsafe fn hint(&self, dc: HDC, width: i32) {
        let hint = if self.picking_window {
            &self.choices.window_hint
        } else {
            &self.choices.area_hint
        };
        if hint.is_empty() {
            return;
        }
        let scale = self.choices.monitor.scale;
        let points = |value: f64| (value * scale).round() as i32;
        let mut text: Vec<u16> = hint.encode_utf16().collect();
        unsafe {
            let font = CreateFontW(
                -points(14.0),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let before = SelectObject(dc, font.into());
            let mut size = RECT::default();
            DrawTextW(
                dc,
                &mut text,
                &mut size,
                DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
            );
            let (w, h) = (size.right + points(32.0), size.bottom + points(16.0));
            let mut plate = RECT {
                left: (width - w) / 2,
                top: points(24.0),
                right: (width + w) / 2,
                bottom: points(24.0) + h,
            };
            let brush = CreateSolidBrush(PLATE);
            FillRect(dc, &plate, brush);
            let _ = DeleteObject(brush.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, WHITE);
            DrawTextW(
                dc,
                &mut text,
                &mut plate,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(dc, before);
            let _ = DeleteObject(font.into());
        }
    }
}

thread_local! {
    static SELECTOR: RefCell<Option<Selector>> = const { RefCell::new(None) };
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    if message == WM_ERASEBKGND {
        return LRESULT(1);
    }
    let at = || (i32::from(long.0 as i16), i32::from((long.0 >> 16) as i16));
    let handled = SELECTOR.with(|selector| {
        // Some calls below send this window messages of their own, as `BeginPaint` does: those
        // are Windows' to answer.
        let Ok(mut selector) = selector.try_borrow_mut() else {
            return false;
        };
        let Some(selector) = selector.as_mut() else {
            return false;
        };
        match message {
            WM_MOUSEMOVE => selector.pointer = at(),
            WM_LBUTTONDOWN => {
                selector.pointer = at();
                if !selector.picking_window {
                    selector.from = Some(at());
                }
                unsafe { SetCapture(window) };
            }
            WM_LBUTTONUP => {
                selector.pointer = at();
                selector.released();
            }
            WM_RBUTTONUP => selector.choice = Some(Choice::Cancelled),
            WM_KEYDOWN if wide.0 == usize::from(VK_ESCAPE.0) => {
                selector.choice = Some(Choice::Cancelled);
            }
            WM_KEYDOWN if wide.0 == usize::from(VK_RETURN.0) => {
                selector.choice = Some(Choice::Whole);
            }
            WM_KEYDOWN if wide.0 == usize::from(VK_SPACE.0) => {
                selector.picking_window = !selector.picking_window;
                selector.from = None;
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = unsafe { BeginPaint(window, &mut paint) };
                selector.paint(dc);
                let _ = unsafe { EndPaint(window, &paint) };
                return true;
            }
            _ => return false,
        }
        let _ = unsafe { InvalidateRect(Some(window), None, false) };
        true
    });
    if message == WM_LBUTTONUP {
        // Outside the borrow: it sends a message of its own.
        let _ = unsafe { ReleaseCapture() };
    }
    if handled {
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(window, message, wide, long) }
}

fn picture_of(monitor: &Monitor) -> Result<(Vec<u8>, (u32, u32)), Error> {
    let _media = Media::enter()?;
    let mut grabber = Grabber::monitor(monitor)?;
    let asked = Instant::now();
    while !grabber.refresh()? {
        if asked.elapsed() > Duration::from_secs(5) {
            return Err(Error("Windows gave no picture of the screen".into()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (picture, size) = grabber.picture();
    Ok((picture.to_vec(), size))
}

/// Shows the selector until something is picked, `cancel` is set, or nobody answers.
pub fn select(choices: Choices, cancel: &Arc<AtomicBool>) -> Result<Choice, Error> {
    let bounds = choices.monitor.bounds;
    let (picture, size) = picture_of(&choices.monitor)?;
    if size != (bounds.width, bounds.height) {
        return Err(Error("the screen changed size".into()));
    }
    let dimmed: Vec<u8> = picture
        .iter()
        .map(|value| (u32::from(*value) * 55 / 100) as u8)
        .collect();
    let picking_window = choices.window_first;
    let selector = Selector {
        bright: Bitmap::new(&picture, size)?,
        dim: Bitmap::new(&dimmed, size)?,
        back: Bitmap::new(&dimmed, size)?,
        picking_window,
        from: None,
        pointer: (-1, -1),
        choice: None,
        choices,
    };
    drop((picture, dimmed));
    SELECTOR.set(Some(selector));
    let shown = show(bounds, cancel);
    SELECTOR.set(None);
    shown
}

fn show(bounds: Rect, cancel: &AtomicBool) -> Result<Choice, Error> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(answer),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            hbrBackground: HBRUSH::default(),
            lpszClassName: w!("LibrelogScreenSelector"),
            ..Default::default()
        };
        // Registered already on every selection but the first.
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("Librelog"),
            WS_POPUP,
            bounds.x,
            bounds.y,
            bounds.width as i32,
            bounds.height as i32,
            None,
            None,
            Some(instance),
            None,
        )?;
        let _ = ShowWindow(window, SW_SHOW);
        let focused = SetForegroundWindow(window).as_bool();
        let _ = SetFocus(Some(window));
        let asked = Instant::now();
        let choice = loop {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let picked = SELECTOR
                .with_borrow(|selector| selector.as_ref().and_then(|held| held.choice.clone()));
            if let Some(choice) = picked {
                break choice;
            }
            // Windows may keep the focus where it was; Escape must still work.
            let escaped = !focused && GetAsyncKeyState(i32::from(VK_ESCAPE.0)) < 0;
            if escaped || cancel.load(Ordering::SeqCst) || asked.elapsed() >= WITHIN {
                break Choice::Cancelled;
            }
            std::thread::sleep(Duration::from_millis(8));
        };
        let _ = DestroyWindow(window);
        // What is left for the window goes with it.
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        Ok(choice)
    }
}
