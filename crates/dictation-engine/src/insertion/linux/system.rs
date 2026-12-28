//! The real clipboard and the ways to send the paste keys.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use arboard::SetExtLinux;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::wrapper::ConnectionExt as _;

use super::paste::{Clipboard, Keyboard, Snapshot};
use super::route::{App, Chord, KeyPath, Session};

/// Kept for the whole run: on X11 (and XWayland) the clipboard holds what
/// Librelog put there only while Librelog serves it.
static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

pub struct SystemClipboard<'a>(std::sync::MutexGuard<'a, Option<arboard::Clipboard>>);

impl SystemClipboard<'_> {
    pub fn open() -> Result<Self, String> {
        let mut guard = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        Ok(Self(guard))
    }

    fn clipboard(&mut self) -> &mut arboard::Clipboard {
        self.0.as_mut().expect("opened")
    }
}

/// Puts `path` on the clipboard as a file, served for as long as Librelog
/// runs or another app takes the clipboard.
pub fn copy_file(path: &Path) -> Result<(), String> {
    SystemClipboard::open()?
        .clipboard()
        .set()
        .file_list(&[path])
        .map_err(|e| e.to_string())
}

impl Clipboard for SystemClipboard<'_> {
    fn snapshot(&mut self) -> Snapshot {
        let clipboard = self.clipboard();
        if let Ok(text) = clipboard.get_text() {
            return Snapshot::Text(text);
        }
        match clipboard.get_image() {
            Ok(image) => Snapshot::Image {
                width: image.width,
                height: image.height,
                rgba: image.bytes.into_owned(),
            },
            // Empty, or a format arboard cannot read: either way nothing
            // can be put back.
            Err(_) => Snapshot::Unreadable,
        }
    }

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        // Clipboard managers that honour the hint skip the transcript.
        self.clipboard()
            .set()
            .exclude_from_history()
            .text(text)
            .map_err(|e| e.to_string())
    }

    fn holds(&mut self, text: &str) -> bool {
        self.clipboard().get_text().is_ok_and(|now| now == text)
    }

    fn put_back(&mut self, snapshot: Snapshot) -> Result<(), String> {
        let clipboard = self.clipboard();
        match snapshot {
            Snapshot::Text(text) => clipboard.set_text(text),
            Snapshot::Image {
                width,
                height,
                rgba,
            } => clipboard.set_image(arboard::ImageData {
                width,
                height,
                bytes: rgba.into(),
            }),
            Snapshot::Unreadable => return Ok(()),
        }
        .map_err(|e| e.to_string())
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

pub fn key_paths() -> Vec<KeyPath> {
    let (wayland, x11, desktop) = (
        env("WAYLAND_DISPLAY"),
        env("DISPLAY"),
        env("XDG_CURRENT_DESKTOP"),
    );
    super::route::key_paths(
        &Session {
            wayland_display: wayland.as_deref(),
            x11_display: x11.as_deref(),
            current_desktop: desktop.as_deref(),
        },
        find_program("wtype").is_some(),
    )
}

/// Sends the chord through each path in turn until one works.
pub struct Keys(pub Vec<KeyPath>);

/// How long a paste waits for a Librelog shortcut still held, then for the
/// desktop to see its keys come up.
const SHORTCUT_RELEASE_WAIT: Duration = Duration::from_secs(2);
const SHORTCUT_RELEASE_SETTLE: Duration = Duration::from_millis(100);

impl Keys {
    /// The portal and wtype press their keys on top of whatever is held:
    /// Control+V with the shortcut's Alt still down is another chord.
    /// XTest waits for the modifiers itself.
    fn wait_for_shortcut_release(&self) {
        if self
            .0
            .iter()
            .any(|path| matches!(path, KeyPath::Portal | KeyPath::Wtype))
            && !anlg_desktop_portal::wait_until_no_shortcut_is_held(Duration::ZERO)
        {
            if !anlg_desktop_portal::wait_until_no_shortcut_is_held(SHORTCUT_RELEASE_WAIT) {
                tracing::info!("a Librelog shortcut is still held; pasting anyway");
            }
            std::thread::sleep(SHORTCUT_RELEASE_SETTLE);
        }
    }

    /// Types `text` as keys through the first path that takes it; a line break is Return.
    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        self.wait_for_shortcut_release();
        type_through(&self.0, |path| match path {
            KeyPath::Portal => {
                let keysyms: Vec<i32> = text.chars().map(|ch| keysym(ch) as i32).collect();
                tokio::runtime::Handle::current().block_on(super::remote::type_keysyms(&keysyms))
            }
            KeyPath::Wtype => wtype_text(text),
            KeyPath::XTest => xtest_type(text),
        })
    }
}

/// Why a path could not type the text, and whether it typed some of it first.
#[derive(Debug)]
pub struct Untyped {
    pub reason: String,
    pub partial: bool,
}

impl Untyped {
    pub fn nothing(reason: String) -> Self {
        Self {
            reason,
            partial: false,
        }
    }
}

/// Types through each path in turn until one works. A path that typed part of the text before it
/// failed ends there: the next one would type that part again.
fn type_through<P: std::fmt::Debug>(
    paths: &[P],
    mut type_with: impl FnMut(&P) -> Result<(), Untyped>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for path in paths {
        match type_with(path) {
            Ok(()) => return Ok(()),
            Err(Untyped { reason, partial }) => {
                errors.push(format!("{path:?}: {reason}"));
                if partial {
                    break;
                }
            }
        }
    }
    Err(if errors.is_empty() {
        "no way to send keys in this session".into()
    } else {
        errors.join("; ")
    })
}

/// The X keysym that types `ch`: Latin-1 as itself, the rest as Unicode keysyms.
pub(super) fn keysym(ch: char) -> u32 {
    match ch {
        '\n' | '\r' => XK_RETURN,
        '\t' => 0xff09,
        ' '..='~' | '\u{a0}'..='\u{ff}' => ch as u32,
        _ => 0x0100_0000 | ch as u32,
    }
}

impl Keyboard for Keys {
    fn send(&mut self, chord: Chord) -> Result<(), String> {
        self.wait_for_shortcut_release();
        let mut errors = Vec::new();
        for path in &self.0 {
            let sent = match path {
                KeyPath::Portal => {
                    tokio::runtime::Handle::current().block_on(super::remote::send(chord))
                }
                KeyPath::Wtype => wtype(chord),
                KeyPath::XTest => xtest(chord),
            };
            match sent {
                Ok(()) => return Ok(()),
                Err(error) => errors.push(format!("{path:?}: {error}")),
            }
        }
        Err(if errors.is_empty() {
            "no way to send keys in this session".into()
        } else {
            errors.join("; ")
        })
    }
}

fn find_program(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

fn wtype(chord: Chord) -> Result<(), String> {
    let args = match chord {
        Chord::Return => vec!["-k", "Return"],
        Chord::ShiftReturn => vec!["-M", "shift", "-k", "Return", "-m", "shift"],
        Chord::ControlReturn => vec!["-M", "ctrl", "-k", "Return", "-m", "ctrl"],
        Chord::Paste => vec!["-M", "ctrl", "-k", "v", "-m", "ctrl"],
        Chord::TerminalPaste => vec![
            "-M", "ctrl", "-M", "shift", "-k", "v", "-m", "shift", "-m", "ctrl",
        ],
        Chord::ShiftInsert => vec!["-M", "shift", "-k", "Insert", "-m", "shift"],
        Chord::Backspace => vec!["-k", "BackSpace"],
        Chord::PageDown => vec!["-k", "Page_Down"],
        Chord::PageUp => vec!["-k", "Page_Up"],
        Chord::AltLeft => vec!["-M", "alt", "-k", "Left", "-m", "alt"],
    };
    run_wtype(&args)
}

/// Types each line as text and each line break as Return. wtype fails before it types when the
/// compositor can't take virtual keys; one stopped at its deadline may have typed some.
fn wtype_text(text: &str) -> Result<(), Untyped> {
    let mut args = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            args.extend(["-k", "Return"]);
        }
        let line = line.trim_end_matches('\r');
        if !line.is_empty() {
            args.extend(["--", line]);
        }
    }
    run_wtype(&args).map_err(|reason| Untyped {
        partial: reason == WTYPE_UNFINISHED,
        reason,
    })
}

const WTYPE_UNFINISHED: &str = "wtype did not finish";

fn run_wtype(args: &[&str]) -> Result<(), String> {
    let program = find_program("wtype").ok_or("wtype is not installed")?;
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            // The compositor lacks the virtual keyboard protocol.
            Some(status) => return Err(format!("wtype exited with {status}")),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(WTYPE_UNFINISHED.into());
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

const XK_CONTROL_L: u32 = 0xffe3;
pub(super) const XK_SHIFT_L: u32 = 0xffe1;
const XK_V: u32 = 0x76;
const XK_RETURN: u32 = 0xff0d;
const XK_INSERT: u32 = 0xff63;
pub(super) const XK_BACKSPACE: u32 = 0xff08;
const XK_PAGE_DOWN: u32 = 0xff56;
const XK_PAGE_UP: u32 = 0xff55;
const XK_ALT_L: u32 = 0xffe9;
const XK_LEFT: u32 = 0xff51;
const KEY_PRESS: u8 = 2;
const KEY_RELEASE: u8 = 3;
/// How long a paste waits for the shortcut's modifiers to come up.
const MODIFIER_WAIT: Duration = Duration::from_secs(2);

fn xtest(chord: Chord) -> Result<(), String> {
    let (connection, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let root = connection.setup().roots[screen].root;
    let keycode = |keysym| keycode(&connection, keysym);
    let control = keycode(XK_CONTROL_L)?;
    let shift = keycode(XK_SHIFT_L)?;
    let v = keycode(XK_V)?;
    wait_for_modifiers(&connection)?;
    let keys = match chord {
        Chord::Return => vec![keycode(XK_RETURN)?],
        Chord::ShiftReturn => vec![shift, keycode(XK_RETURN)?],
        Chord::ControlReturn => vec![control, keycode(XK_RETURN)?],
        Chord::Paste => vec![control, v],
        Chord::TerminalPaste => vec![control, shift, v],
        Chord::ShiftInsert => vec![shift, keycode(XK_INSERT)?],
        Chord::Backspace => vec![keycode(XK_BACKSPACE)?],
        Chord::PageDown => vec![keycode(XK_PAGE_DOWN)?],
        Chord::PageUp => vec![keycode(XK_PAGE_UP)?],
        Chord::AltLeft => vec![keycode(XK_ALT_L)?, keycode(XK_LEFT)?],
    };
    let result = xtest_press(&connection, root, &keys);
    connection.sync().map_err(|e| e.to_string())?;
    result
}

/// Presses `keys` together, then releases them in reverse order.
pub(super) fn xtest_press(
    connection: &impl Connection,
    root: u32,
    keys: &[u8],
) -> Result<(), String> {
    let fake = |kind, code| {
        connection
            .xtest_fake_input(kind, code, x11rb::CURRENT_TIME, root, 0, 0, 0)
            .map(drop)
            .map_err(|e| e.to_string())
    };
    let mut result = Ok(());
    for &code in keys {
        result = fake(KEY_PRESS, code);
        if result.is_err() {
            break;
        }
    }
    for &code in keys.iter().rev() {
        let released = fake(KEY_RELEASE, code);
        result = result.and(released);
    }
    result
}

/// Types `text` key by key on the active layout, with Shift where a character needs it. Fails
/// before typing anything when the layout has no key for one of its characters.
fn xtest_type(text: &str) -> Result<(), Untyped> {
    let nothing = |error: String| Untyped::nothing(error);
    let (connection, screen) = x11rb::connect(None).map_err(|e| nothing(e.to_string()))?;
    let root = connection.setup().roots[screen].root;
    let setup = connection.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let mapping = connection
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| nothing(e.to_string()))?
        .reply()
        .map_err(|e| nothing(e.to_string()))?;
    let per = mapping.keysyms_per_keycode.max(1) as usize;
    let shift = keycode(&connection, XK_SHIFT_L).map_err(nothing)?;
    let keys = text
        .chars()
        .map(|ch| {
            let sym = keysym(ch);
            mapping
                .keysyms
                .chunks(per)
                .enumerate()
                .find_map(|(index, syms)| {
                    let code = min + index as u8;
                    if syms.first() == Some(&sym) {
                        Some(vec![code])
                    } else if syms.get(1) == Some(&sym) {
                        Some(vec![shift, code])
                    } else {
                        None
                    }
                })
                .ok_or_else(|| format!("no key types {ch:?} on this keyboard layout"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(nothing)?;
    wait_for_modifiers(&connection).map_err(nothing)?;
    let partial = |reason| Untyped {
        reason,
        partial: true,
    };
    for chord in keys {
        xtest_press(&connection, root, &chord).map_err(partial)?;
    }
    connection.sync().map_err(|e| partial(e.to_string()))
}

pub(super) fn keycode(connection: &impl Connection, keysym: u32) -> Result<u8, String> {
    let setup = connection.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let mapping = connection
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    let per = mapping.keysyms_per_keycode.max(1) as usize;
    mapping
        .keysyms
        .chunks(per)
        .position(|syms| syms.contains(&keysym))
        .map(|index| min + index as u8)
        .ok_or_else(|| format!("no key produces keysym {keysym:#x}"))
}

/// A Control+V sent while the user still holds Alt or Shift reaches the app
/// as another chord.
fn wait_for_modifiers(connection: &impl Connection) -> Result<(), String> {
    modifiers_up(connection, MODIFIER_WAIT).map(drop)
}

/// Waits up to `limit` for every modifier key to be up; whether they are.
pub(super) fn modifiers_up(connection: &impl Connection, limit: Duration) -> Result<bool, String> {
    let modifiers = connection
        .get_modifier_mapping()
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?
        .keycodes;
    let deadline = Instant::now() + limit;
    loop {
        let down = connection
            .query_keymap()
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?
            .keys;
        let held = modifiers
            .iter()
            .filter(|&&code| code != 0)
            .any(|&code| down[code as usize / 8] & (1 << (code % 8)) != 0);
        if !held {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether this is an X11 session: XWayland knows only its own windows.
pub fn x11_session() -> bool {
    env("WAYLAND_DISPLAY").is_none_or(|display| display.is_empty())
}

fn atom(connection: &impl Connection, name: &[u8]) -> Option<u32> {
    connection
        .intern_atom(false, name)
        .ok()?
        .reply()
        .ok()
        .map(|reply| reply.atom)
}

fn window_pid(connection: &impl Connection, window: u32) -> Option<u32> {
    connection
        .get_property(
            false,
            window,
            atom(connection, b"_NET_WM_PID")?,
            AtomEnum::CARDINAL,
            0,
            1,
        )
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()
}

pub(super) fn active_window(connection: &impl Connection, root: u32) -> Option<(u32, Option<u32>)> {
    let window = connection
        .get_property(
            false,
            root,
            atom(connection, b"_NET_ACTIVE_WINDOW")?,
            AtomEnum::WINDOW,
            0,
            1,
        )
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()
        .filter(|window| *window != 0)?;
    Some((window, window_pid(connection, window)))
}

/// A window's title, and its instance and class, as its app sets them.
pub(super) fn window_names(
    connection: &impl Connection,
    window: u32,
) -> (Option<String>, Vec<String>) {
    let text = |name: Option<u32>, kind: Option<u32>| {
        let reply = connection
            .get_property(false, window, name?, kind?, 0, 1024)
            .ok()?
            .reply()
            .ok()?;
        (!reply.value.is_empty()).then_some(reply.value)
    };
    let title = text(
        atom(connection, b"_NET_WM_NAME"),
        atom(connection, b"UTF8_STRING"),
    )
    .map(|title| String::from_utf8_lossy(&title).into_owned());
    let classes = text(
        Some(AtomEnum::WM_CLASS.into()),
        Some(AtomEnum::STRING.into()),
    )
    .unwrap_or_default()
    .split(|byte| *byte == 0)
    .map(|name| String::from_utf8_lossy(name).into_owned())
    .collect();
    (title, classes)
}

/// The active window in an X11 session, with its process when it names one.
pub fn x11_active_window() -> Option<(u32, Option<u32>)> {
    if !x11_session() {
        return None;
    }
    let (connection, screen) = x11rb::connect(None).ok()?;
    active_window(&connection, connection.setup().roots[screen].root)
}

/// Asks the window manager to activate `window`, only while it is still `pid`'s, as a pager
/// does (xdotool's `windowactivate`), which focus-stealing prevention lets through.
pub fn x11_activate(window: u32, pid: u32) -> bool {
    use x11rb::protocol::xproto::{ClientMessageEvent, EventMask};
    if !x11_session() {
        return false;
    }
    let Ok((connection, screen)) = x11rb::connect(None) else {
        return false;
    };
    let root = connection.setup().roots[screen].root;
    if window_pid(&connection, window) != Some(pid) {
        return false;
    }
    let Some(active) = atom(&connection, b"_NET_ACTIVE_WINDOW") else {
        return false;
    };
    let event = ClientMessageEvent::new(32, window, active, [2, x11rb::CURRENT_TIME, 0, 0, 0]);
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )
        .is_ok()
        && connection.flush().is_ok()
}

/// The active window's app in an X11 session, which AT-SPI may not know.
pub fn x11_active_app() -> Option<App> {
    if !x11_session() {
        return None;
    }
    let (connection, screen) = x11rb::connect(None).ok()?;
    let (window, pid) = active_window(&connection, connection.setup().roots[screen].root)?;
    let (_, classes) = window_names(&connection, window);
    Some(App {
        name: classes.into_iter().next().unwrap_or_default(),
        pid,
        executable: pid.and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok()),
        toolkit: None,
        class: None,
    })
}

/// KWin's active window as an app, with its executable when its process can
/// be read.
pub fn kwin_app(window: crate::kwin::Window) -> App {
    App {
        name: window.name,
        pid: window.pid,
        executable: window
            .pid
            .and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok()),
        toolkit: None,
        class: Some(window.class)
            .filter(|class| !class.is_empty())
            .or(window.desktop_file),
    }
}

pub fn exists(path: &Path) -> bool {
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_typed_part_of_the_text_is_not_followed_by_another_typing_it_again() {
        let mut tried = Vec::new();
        let failed = type_through(&["portal", "wtype", "xtest"], |path| {
            tried.push(*path);
            Err(Untyped {
                reason: "stopped".into(),
                partial: *path == "wtype",
            })
        });
        assert!(failed.is_err());
        assert_eq!(tried, ["portal", "wtype"]);
    }
}
