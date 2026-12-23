//! The pointer as an X session tells it.

use x11rb::protocol::xproto::{ConnectionExt as _, KeyButMask};
use x11rb::rust_connection::RustConnection;

use super::pointer::{Mouse, Reading};

/// Whether this is an X session: XWayland's pointer is not the desktop's.
pub fn followed() -> bool {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("x11") => true,
        Ok("wayland") => false,
        _ => std::env::var_os("WAYLAND_DISPLAY").is_none_or(|display| display.is_empty()),
    }
}

/// One connection for the recording: it is asked 60 times a second.
pub struct Server {
    connection: RustConnection,
    root: u32,
    /// Every key that is not a modifier, as `query_keymap` numbers them.
    keys: [u8; 32],
}

impl Server {
    pub fn connect() -> Result<Self, String> {
        let text = |error: &dyn std::fmt::Display| error.to_string();
        let (connection, screen) = x11rb::connect(None).map_err(|error| text(&error))?;
        let root = x11rb::connection::Connection::setup(&connection).roots[screen].root;
        let modifiers = connection
            .get_modifier_mapping()
            .map_err(|error| text(&error))?
            .reply()
            .map_err(|error| text(&error))?;
        let mut keys = [0xff_u8; 32];
        for code in modifiers.keycodes {
            keys[usize::from(code / 8)] &= !(1 << (code % 8));
        }
        Ok(Self {
            connection,
            root,
            keys,
        })
    }
}

impl Mouse for Server {
    fn read(&self) -> Option<Reading> {
        let pointer = self
            .connection
            .query_pointer(self.root)
            .ok()?
            .reply()
            .ok()?;
        let has = |mask: KeyButMask| pointer.mask.contains(mask);
        let control = has(KeyButMask::CONTROL);
        let mut others = has(KeyButMask::SHIFT) || has(KeyButMask::MOD1) || has(KeyButMask::MOD4);
        if control && !others {
            let held = self.connection.query_keymap().ok()?.reply().ok()?;
            others = held
                .keys
                .iter()
                .zip(&self.keys)
                .any(|(held, key)| held & key != 0);
        }
        Some(Reading {
            x: i32::from(pointer.root_x),
            y: i32::from(pointer.root_y),
            primary: has(KeyButMask::BUTTON1),
            secondary: has(KeyButMask::BUTTON3),
            control,
            others,
        })
    }
}
