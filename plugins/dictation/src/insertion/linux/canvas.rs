//! Live typing into the web editors that draw their own text and hide it from accessibility
//! ([`is_canvas_editor`]), in an X11 session: XTest presses the keys, and XInput's raw events on
//! the same connection tell whether the person typed or clicked meanwhile. What to press is
//! decided in [`LiveCanvas`](anlg_dictation_core::live_canvas::LiveCanvas).
//!
//! A Wayland compositor tells no app what is typed elsewhere, so Backspace could erase the
//! person's own words there: the portal and wtype are left out. Where the compositor or IBus lets
//! Librelog show words underlined, it does so in these editors too.

use std::time::Duration;

use anlg_dictation_core::context::is_browser;
use anlg_dictation_core::live_canvas::{Canvas, Pressed, is_canvas_editor};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, ModMask};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::system::{self, XK_BACKSPACE, XK_SHIFT_L, keycode, keysym, modifiers_up, xtest_press};
use super::{accessible, input_method};
use crate::insertion::other_insertions;
use crate::modes::FocusSource as _;

/// How long a finished dictation waits for the shortcut's modifiers to come up, and how long the
/// words still being spoken do.
const RELEASE_WAIT: Duration = Duration::from_secs(2);
const BRIEF_WAIT: Duration = Duration::from_millis(200);
/// How long a shortcut heard here may take to be counted as Librelog's own.
const OWN_PRESS_WAIT: Duration = Duration::from_millis(80);
/// How long the browser gets to read the last keys before those lent to it are taken back.
const READ_WAIT: Duration = Duration::from_millis(200);
/// `XIAllMasterDevices`.
const ALL_MASTER_DEVICES: u16 = 1;
/// The core keyboard (`XkbUseCoreKbd`).
const CORE_KEYBOARD: xkb::DeviceSpec = 0x0100;

/// The window typed into, and what happened to it since.
pub struct Editor {
    connection: RustConnection,
    root: u32,
    window: (u32, Option<u32>),
    keymap: Keymap,
    modifiers: Vec<u8>,
    shift: u8,
    backspace: u8,
    /// Keys pressed by anyone, and those pressed here.
    heard: u64,
    pressed: u64,
    clicked: bool,
    shortcut_presses: u64,
    insertions: u64,
}

impl Editor {
    /// The editor in front, if it is one that needs this and X11 can type into it.
    pub async fn open() -> Option<Self> {
        if !system::x11_session() {
            return None;
        }
        let field = accessible::focused_field().await;
        if field.is_password() {
            return None;
        }
        let app = field.facts().await.and_then(|facts| facts.bundle_id);
        let browser = app.as_deref().is_some_and(is_browser);
        let url = if browser {
            field.page_url().await
        } else {
            None
        };
        let known = field.is_known();
        let editor =
            tokio::task::spawn_blocking(move || Self::connect(browser, known, url.as_deref()))
                .await
                .ok()?
                .inspect_err(|error| tracing::info!(%error, "live typing can't use the keyboard"))
                .ok()
                .flatten()?;
        if input_method::composes().await {
            tracing::info!("an input method takes the keys, so live typing can't");
            return None;
        }
        Some(editor)
    }

    /// `known` is whether the focused element is, and `url` the address of the page it is in.
    fn connect(browser: bool, known: bool, url: Option<&str>) -> Result<Option<Self>, String> {
        let error = |error: &dyn std::fmt::Display| error.to_string();
        let (connection, screen) = RustConnection::connect(None).map_err(|e| error(&e))?;
        let root = connection.setup().roots[screen].root;
        let Some(window) = system::active_window(&connection, root) else {
            return Ok(None);
        };
        let (title, classes) = system::window_names(&connection, window.0);
        let browser = browser || classes.iter().any(|class| is_browser(class));
        // The title is the page's even while the address bar has focus.
        let title = title.filter(|_| !known);
        if !browser || !is_canvas_editor(url, title.as_deref()) {
            return Ok(None);
        }
        for extension in [xinput::X11_EXTENSION_NAME, xkb::X11_EXTENSION_NAME] {
            connection
                .extension_information(extension)
                .map_err(|e| error(&e))?
                .ok_or_else(|| format!("the {extension} extension is missing"))?;
        }
        // From 2.2 on, raw events come through other apps' grabs too.
        connection
            .xinput_xi_query_version(2, 2)
            .map_err(|e| error(&e))?
            .reply()
            .map_err(|e| error(&e))?;
        connection
            .xkb_use_extension(1, 0)
            .map_err(|e| error(&e))?
            .reply()
            .map_err(|e| error(&e))?;
        connection
            .xinput_xi_select_events(
                root,
                &[xinput::EventMask {
                    deviceid: ALL_MASTER_DEVICES,
                    mask: vec![
                        xinput::XIEventMask::RAW_KEY_PRESS
                            | xinput::XIEventMask::RAW_BUTTON_PRESS
                            | xinput::XIEventMask::RAW_TOUCH_BEGIN,
                    ],
                }],
            )
            .map_err(|e| error(&e))?
            .check()
            .map_err(|e| error(&e))?;
        let modifiers = connection
            .get_modifier_mapping()
            .map_err(|e| error(&e))?
            .reply()
            .map_err(|e| error(&e))?
            .keycodes;
        Ok(Some(Self {
            keymap: Keymap::read(&connection)?,
            shift: keycode(&connection, XK_SHIFT_L)?,
            backspace: keycode(&connection, XK_BACKSPACE)?,
            connection,
            root,
            window,
            modifiers,
            heard: 0,
            pressed: 0,
            clicked: false,
            shortcut_presses: anlg_desktop_portal::shortcut_presses(),
            insertions: other_insertions(),
        }))
    }

    /// Takes in every event so far, which the server sends before it answers a round trip.
    fn listen(&mut self) -> Result<(), String> {
        self.connection.sync().map_err(|e| e.to_string())?;
        while let Some(event) = self
            .connection
            .poll_for_event()
            .map_err(|e| e.to_string())?
        {
            match touch(&event, &self.modifiers) {
                Some(Touch::Press) => self.heard += 1,
                Some(Touch::Click) => self.clicked = true,
                None => {}
            }
        }
        Ok(())
    }

    fn typed(&self) -> bool {
        let shortcuts =
            anlg_desktop_portal::shortcut_presses().saturating_sub(self.shortcut_presses);
        self.heard > self.pressed + shortcuts
    }

    /// The active layout's number and whether Caps Lock is on.
    fn keyboard(&self) -> Option<(usize, bool)> {
        let state = self
            .connection
            .xkb_get_state(CORE_KEYBOARD)
            .ok()?
            .reply()
            .ok()?;
        Some((
            u8::from(state.group).into(),
            u16::from(state.locked_mods) & u16::from(ModMask::LOCK) != 0,
        ))
    }

    fn press(&mut self, erase: usize, keys: &[(u8, bool)]) -> Result<(), String> {
        for _ in 0..erase {
            self.pressed += 1;
            xtest_press(&self.connection, self.root, &[self.backspace])?;
        }
        for &(code, shifted) in keys {
            self.pressed += 1;
            if shifted {
                xtest_press(&self.connection, self.root, &[self.shift, code])?;
            } else {
                xtest_press(&self.connection, self.root, &[code])?;
            }
        }
        self.connection.sync().map_err(|e| e.to_string())
    }
}

/// What an event says the person did to the document.
#[derive(Debug, PartialEq)]
enum Touch {
    /// A key, or a button that may be a dictation shortcut: Librelog's own are counted.
    Press,
    Click,
}

fn touch(event: &Event, modifiers: &[u8]) -> Option<Touch> {
    match event {
        Event::XinputRawKeyPress(key) => {
            (!modifiers.iter().any(|&code| u32::from(code) == key.detail)).then_some(Touch::Press)
        }
        Event::XinputRawButtonPress(button) => match button.detail {
            1 | 3 => Some(Touch::Click),
            // The wheel doesn't move the caret.
            4..=7 => None,
            // The middle one pastes and the side ones, from 8 on, leave the page.
            _ => Some(Touch::Press),
        },
        Event::XinputRawTouchBegin(_) => Some(Touch::Click),
        _ => None,
    }
}

impl Canvas for Editor {
    fn released(&mut self, wait: bool) -> bool {
        let limit = if wait { RELEASE_WAIT } else { BRIEF_WAIT };
        modifiers_up(&self.connection, limit).unwrap_or(false)
    }

    fn untouched(&mut self) -> bool {
        if self.listen().is_err() {
            return false;
        }
        if self.typed() {
            std::thread::sleep(OWN_PRESS_WAIT);
        }
        !self.typed()
            && !self.clicked
            && other_insertions() == self.insertions
            && system::active_window(&self.connection, self.root) == Some(self.window)
    }

    /// Characters the layout has no key for, as those it types with a dead key, take a spare one.
    fn can_type(&mut self, text: &str) -> bool {
        let Some((group, caps)) = self.keyboard() else {
            return false;
        };
        !(caps && text.chars().any(char::is_alphabetic))
            && text.chars().all(|ch| {
                self.keymap.key(group, keysym(ch)).is_some()
                    || self
                        .keymap
                        .lend(&self.connection, keysym(ch))
                        .inspect_err(|error| tracing::info!(%error, "no key for a character"))
                        .is_ok()
            })
    }

    fn retype(&mut self, erase: usize, text: &str) -> Pressed {
        let Some((group, _)) = self.keyboard() else {
            return Pressed::Refused;
        };
        let Some(keys) = text
            .chars()
            .map(|ch| self.keymap.key(group, keysym(ch)))
            .collect::<Option<Vec<_>>>()
        else {
            return Pressed::Refused;
        };
        if !modifiers_up(&self.connection, Duration::ZERO).unwrap_or(false) {
            return Pressed::Held;
        }
        match self.press(erase, &keys) {
            Ok(()) => Pressed::Done,
            Err(error) => {
                tracing::warn!(%error, "live typing stopped");
                Pressed::Refused
            }
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if !self.keymap.lent.is_empty() {
            std::thread::sleep(READ_WAIT);
            self.keymap.take_back(&self.connection);
        }
    }
}

/// The keyboard's keys, and the unused ones lent to characters it can't type.
struct Keymap {
    first: u8,
    per_key: usize,
    keysyms: Vec<u32>,
    lent: Vec<u8>,
}

impl Keymap {
    fn read(connection: &RustConnection) -> Result<Self, String> {
        let setup = connection.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let mapping = connection
            .get_keyboard_mapping(first, last - first + 1)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            first,
            per_key: mapping.keysyms_per_keycode.max(1).into(),
            keysyms: mapping.keysyms,
            lent: Vec::new(),
        })
    }

    /// The key that types `keysym` on the layout `group`, and whether it takes Shift. A key with
    /// nothing of its own on the second layout has there what it has on the first.
    fn key(&self, group: usize, keysym: u32) -> Option<(u8, bool)> {
        // The core protocol tells two layouts, each with a plain and a shifted symbol.
        if group > 1 {
            return None;
        }
        self.keysyms
            .chunks(self.per_key)
            .enumerate()
            .find_map(|(index, symbols)| {
                let own = symbols.get(group * 2..).unwrap_or_default();
                let symbols = if own.iter().take(2).any(|&symbol| symbol != 0) {
                    own
                } else {
                    symbols
                };
                let shifted = symbols
                    .iter()
                    .take(2)
                    .position(|&symbol| symbol == keysym)?;
                Some((self.first.checked_add(index as u8)?, shifted == 1))
            })
    }

    /// Puts `keysym` on a key that has none until [`Keymap::take_back`].
    fn lend(&mut self, connection: &RustConnection, keysym: u32) -> Result<(), String> {
        let index = self
            .keysyms
            .chunks(self.per_key)
            .rposition(|symbols| symbols.iter().all(|&symbol| symbol == 0))
            .ok_or("the keyboard has no unused key left")?;
        let code = self.first + index as u8;
        connection
            .change_keyboard_mapping(1, code, 2, &[keysym, keysym])
            .map_err(|e| e.to_string())?
            .check()
            .map_err(|e| e.to_string())?;
        self.lent.push(code);
        let at = index * self.per_key;
        let end = (at + 2).min(self.keysyms.len());
        self.keysyms[at..end].fill(keysym);
        Ok(())
    }

    fn take_back(&mut self, connection: &RustConnection) {
        for code in self.lent.drain(..) {
            let _ = connection.change_keyboard_mapping(1, code, 1, &[0]);
        }
        let _ = connection.sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_and_the_side_buttons_count_as_touching_the_document_and_the_wheel_does_not() {
        let button = |detail| {
            Event::XinputRawButtonPress(xinput::RawButtonPressEvent {
                detail,
                ..Default::default()
            })
        };
        let key = |detail| {
            Event::XinputRawKeyPress(xinput::RawKeyPressEvent {
                detail,
                ..Default::default()
            })
        };
        let of = |event: &Event| touch(event, &[50, 0]);
        assert_eq!(of(&button(1)), Some(Touch::Click));
        assert_eq!(
            of(&Event::XinputRawTouchBegin(Default::default())),
            Some(Touch::Click)
        );
        for pressed in [button(2), button(8), button(9), key(38)] {
            assert_eq!(of(&pressed), Some(Touch::Press));
        }
        for nothing in [button(4), button(7), key(50)] {
            assert_eq!(of(&nothing), None);
        }
    }

    #[test]
    fn a_key_is_looked_for_on_the_active_layout() {
        let [a, upper, be, upper_be, one, bang] = [0x61, 0x41, 0x6c2, 0x6e2, 0x31, 0x21];
        let keymap = Keymap {
            first: 8,
            per_key: 4,
            keysyms: vec![a, upper, be, upper_be, one, bang, 0, 0],
            lent: Vec::new(),
        };
        assert_eq!(keymap.key(0, upper), Some((8, true)));
        assert_eq!(keymap.key(0, be), None);
        assert_eq!(keymap.key(1, be), Some((8, false)));
        assert_eq!(keymap.key(1, a), None);
        assert_eq!(keymap.key(1, bang), Some((9, true)));
    }
}
