//! Windows: low-level keyboard and mouse hooks on a thread of their own,
//! running its message loop. Every key passes through untouched except a
//! bound mouse button's clicks. A chord of Alt or Windows alone would open
//! a menu or Start on its release, so that release is masked: held back,
//! an unassigned key tapped, and the release sent again. Ported from Hex's
//! `src/windows/input.rs` and `src/windows/input/modifiers.rs` (MIT,
//! © 2026 Christopher Langton).

use std::{
    sync::{Mutex, mpsc},
    thread::{self, JoinHandle},
    time::Instant,
};

use windows::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG,
            MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
            UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
            WM_MBUTTONDOWN, WM_MBUTTONUP, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP,
            WM_XBUTTONDOWN, WM_XBUTTONUP,
        },
    },
};

use super::Sink;
use crate::chord::{Chord, Chords, Hand, Key, Modifier, Step};

/// Marks the keys Librelog sends, so the hook lets them through.
const INJECTED: usize = 0x4C42_4C47;
/// An unassigned virtual key: tapped between Alt or Windows and its
/// release, it makes them a chord instead of a menu tap.
const MASK_KEY: u16 = 0xE8;
/// AltGr's synthesized Left Ctrl carries this scan code bit.
const ALTGR_CONTROL: u32 = 0x200;

struct State {
    chords: Chords,
    sink: Sink,
}

/// The hooks' callbacks take no context, so they find their chords here.
static STATE: Mutex<Option<State>> = Mutex::new(None);

pub struct Hooks {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Hooks {
    pub(super) fn run(chords: Vec<(usize, Chord)>, sink: Sink) -> Result<Self, String> {
        *lock() = Some(State {
            chords: Chords::new(chords),
            sink,
        });
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("shortcut-windows-hooks".into())
            .spawn(move || run_hooks(ready))
            .map_err(|e| e.to_string());
        let started = thread.and_then(|thread| match started.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err("The Windows shortcut hooks stopped.".into()),
        });
        if started.is_err() {
            lock().take();
        }
        started
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        // SAFETY: posts to the hook thread's own message queue.
        let posted = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Err(error) = posted {
            tracing::warn!(%error, "could not stop the Windows shortcut hooks");
        } else if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        lock().take();
    }
}

fn lock() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn run_hooks(ready: mpsc::Sender<Result<u32, String>>) {
    // SAFETY: plain Win32 calls on this thread; the hooks are removed on
    // the same thread before it ends.
    unsafe {
        let mut message = MSG::default();
        // Creates the queue `PostThreadMessageW` stops the loop through.
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0);
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0);
        let (keyboard, mouse) = match (keyboard, mouse) {
            (Ok(keyboard), Ok(mouse)) => (keyboard, mouse),
            (keyboard, mouse) => {
                let error = [&keyboard, &mouse]
                    .into_iter()
                    .find_map(|hook| hook.as_ref().err().map(|e| e.to_string()))
                    .unwrap_or_default();
                unhook([keyboard.ok(), mouse.ok()]);
                let _ = ready.send(Err(format!(
                    "Could not watch the keyboard and mouse for the shortcut: {error}"
                )));
                return;
            }
        };
        if ready.send(Ok(GetCurrentThreadId())).is_err() {
            unhook([Some(keyboard), Some(mouse)]);
            return;
        }
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
        unhook([Some(keyboard), Some(mouse)]);
    }
}

fn unhook(hooks: [Option<HHOOK>; 2]) {
    for hook in hooks.into_iter().flatten() {
        // SAFETY: a hook this thread installed.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
    }
}

fn step(key: Key, down: bool) -> Step {
    let mut state = lock();
    let Some(State { chords, sink }) = state.as_mut() else {
        return Step::default();
    };
    chords.event(key, down, Instant::now(), &mut *sink)
}

/// The modifier a low-level hook's virtual key names; the hook reports
/// each side's own key.
fn modifier(vk: u32) -> Option<Key> {
    use Hand::{Left, Right};
    use Modifier::*;
    Some(match vk {
        0xA0 | 0x10 => Key::Modifier(Shift, Left),
        0xA1 => Key::Modifier(Shift, Right),
        0xA2 | 0x11 => Key::Modifier(Control, Left),
        0xA3 => Key::Modifier(Control, Right),
        0xA4 | 0x12 => Key::Modifier(Alt, Left),
        0xA5 => Key::Modifier(Alt, Right),
        0x5B => Key::Modifier(Meta, Left),
        0x5C => Key::Modifier(Meta, Right),
        _ => return None,
    })
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let pass = || unsafe { CallNextHookEx(None, code, wparam, lparam) };
    let message = wparam.0 as u32;
    let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
    if code != HC_ACTION as i32 || !(down || matches!(message, WM_KEYUP | WM_SYSKEYUP)) {
        return pass();
    }
    // SAFETY: Windows passes a live KBDLLHOOKSTRUCT for HC_ACTION.
    let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let altgr_control = event.vkCode == 0xA2 && event.scanCode & ALTGR_CONTROL != 0;
    if event.dwExtraInfo == INJECTED || altgr_control {
        return pass();
    }
    let key = modifier(event.vkCode).unwrap_or(Key::Other(event.vkCode));
    let step = step(key, down);
    if step.consume || (step.mask && replay_masked_release(event)) {
        return LRESULT(1);
    }
    pass()
}

/// Taps the mask key, then sends the held-back release again, so Windows
/// sees a chord instead of Alt or Windows alone.
fn replay_masked_release(release: &KBDLLHOOKSTRUCT) -> bool {
    let extended = if release.flags.contains(LLKHF_EXTENDED) {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let input = |vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECTED,
            },
        },
    };
    let inputs = [
        input(MASK_KEY, 0, KEYBD_EVENT_FLAGS(0)),
        input(MASK_KEY, 0, KEYEVENTF_KEYUP),
        input(
            release.vkCode as u16,
            release.scanCode as u16,
            KEYEVENTF_KEYUP | extended,
        ),
    ];
    // SAFETY: three fully initialized keyboard inputs.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let pass = || unsafe { CallNextHookEx(None, code, wparam, lparam) };
    if code != HC_ACTION as i32 {
        return pass();
    }
    // SAFETY: Windows passes a live MSLLHOOKSTRUCT for HC_ACTION.
    let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
    let (button, down) = match wparam.0 as u32 {
        WM_LBUTTONDOWN => (1, true),
        WM_RBUTTONDOWN => (2, true),
        WM_MBUTTONDOWN => (3, true),
        WM_MBUTTONUP => (3, false),
        message @ (WM_XBUTTONDOWN | WM_XBUTTONUP) => match event.mouseData >> 16 {
            1 => (4, message == WM_XBUTTONDOWN),
            2 => (5, message == WM_XBUTTONDOWN),
            _ => return pass(),
        },
        _ => return pass(),
    };
    if event.dwExtraInfo == INJECTED {
        return pass();
    }
    if step(Key::Button(button), down).consume {
        return LRESULT(1);
    }
    pass()
}
