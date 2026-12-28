//! X11: XInput 2 raw key and button events on the root window tell every
//! chord what is held without taking any key from other apps; a passive
//! grab on each bound mouse button keeps that button's clicks from them.
//! The X11 button numbers follow Hex's `src/linux/input.rs` (MIT, © 2026
//! Christopher Langton).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        xinput::{self, ConnectionExt as _},
        xproto::{ButtonIndex, ConnectionExt as _, EventMask, GrabMode, ModMask, Window},
    },
    rust_connection::RustConnection,
};

use super::Sink;
use crate::chord::{Chord, Chords, Hand, Key, Modifier};

const POLL_INTERVAL: Duration = Duration::from_millis(8);
/// `XIAllMasterDevices`.
const ALL_MASTER_DEVICES: u16 = 1;

pub struct Hooks {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Hooks {
    pub(super) fn run(chords: Vec<(usize, Chord)>, mut sink: Sink) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("shortcut-x11-chords".into())
            .spawn(move || {
                let mut chords = Chords::new(chords);
                let display = match Display::open(&chords) {
                    Ok(display) => {
                        let _ = ready.send(Ok(()));
                        display
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if let Err(error) = display.listen(&mut chords, &mut sink, &stopping) {
                    tracing::warn!(%error, "the X11 dictation shortcuts stopped");
                }
            })
            .map_err(|e| e.to_string())?;
        started
            .recv()
            .map_err(|_| "The X11 shortcut thread stopped.".to_string())??;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Display {
    connection: RustConnection,
    root: Window,
    /// The modifier each keycode is, by keycode.
    modifiers: [Option<Key>; 256],
    grabs: Vec<(ButtonIndex, ModMask)>,
}

impl Display {
    fn open(chords: &Chords) -> Result<Self, String> {
        let error = |e: &dyn std::fmt::Display| format!("Could not use X11 for the shortcut: {e}");
        let (connection, screen) = RustConnection::connect(None).map_err(|e| error(&e))?;
        let root = connection.setup().roots[screen].root;
        if connection
            .extension_information(xinput::X11_EXTENSION_NAME)
            .map_err(|e| error(&e))?
            .is_none()
        {
            return Err(error(&"the X Input extension is missing"));
        }
        connection
            .xinput_xi_query_version(2, 2)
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
                            | xinput::XIEventMask::RAW_KEY_RELEASE
                            | xinput::XIEventMask::RAW_BUTTON_PRESS
                            | xinput::XIEventMask::RAW_BUTTON_RELEASE,
                    ],
                }],
            )
            .map_err(|e| error(&e))?
            .check()
            .map_err(|e| error(&e))?;
        let modifiers = modifier_keycodes(&connection).map_err(|e| error(&e))?;
        let mut display = Self {
            connection,
            root,
            modifiers,
            grabs: Vec::new(),
        };
        for chord in chords.buttons() {
            display.grab(&chord)?;
        }
        display.connection.flush().map_err(|e| error(&e))?;
        Ok(display)
    }

    /// Keeps the chord's button, with its modifiers and whatever lock
    /// keys, from other apps.
    fn grab(&mut self, chord: &Chord) -> Result<(), String> {
        let Some(button) = chord.button.and_then(x11_button) else {
            return Ok(());
        };
        let mut mask = ModMask::from(0u16);
        for (modifier, bit) in [
            (Modifier::Control, ModMask::CONTROL),
            (Modifier::Shift, ModMask::SHIFT),
            (Modifier::Alt, ModMask::M1),
            (Modifier::Meta, ModMask::M4),
        ] {
            if chord.side(modifier).is_some() {
                mask |= bit;
            }
        }
        let button = ButtonIndex::from(button);
        for locks in [
            ModMask::from(0u16),
            ModMask::LOCK,
            ModMask::M2,
            ModMask::LOCK | ModMask::M2,
        ] {
            let modifiers = mask | locks;
            let cookie = self
                .connection
                .grab_button(
                    false,
                    self.root,
                    EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                    x11rb::NONE,
                    x11rb::NONE,
                    button,
                    modifiers,
                )
                .map_err(|e| e.to_string())?;
            cookie
                .check()
                .map_err(|_| "Another app already uses this mouse button.".to_string())?;
            self.grabs.push((button, modifiers));
        }
        Ok(())
    }

    fn listen(
        &self,
        chords: &mut Chords,
        sink: &mut Sink,
        stop: &AtomicBool,
    ) -> Result<(), String> {
        while !stop.load(Ordering::SeqCst) {
            let Some(event) = self
                .connection
                .poll_for_event()
                .map_err(|e| e.to_string())?
            else {
                thread::sleep(POLL_INTERVAL);
                continue;
            };
            let (key, down) = match event {
                Event::XinputRawKeyPress(event) => (self.key(event.detail), true),
                Event::XinputRawKeyRelease(event) => (self.key(event.detail), false),
                Event::XinputRawButtonPress(event) => match mouse_number(event.detail) {
                    Some(button) => (Key::Button(button), true),
                    None => continue,
                },
                Event::XinputRawButtonRelease(event) => match mouse_number(event.detail) {
                    Some(button) => (Key::Button(button), false),
                    None => continue,
                },
                _ => continue,
            };
            let step = chords.event(key, down, Instant::now(), &mut *sink);
            // Dictation hears the button too, and must not take it for the person clicking.
            if step.consume && down {
                anlg_desktop_portal::note_shortcut_press();
            }
        }
        Ok(())
    }

    fn key(&self, keycode: u32) -> Key {
        usize::try_from(keycode)
            .ok()
            .and_then(|index| self.modifiers.get(index).copied().flatten())
            .unwrap_or(Key::Other(keycode))
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        for (button, modifiers) in self.grabs.drain(..) {
            let _ = self.connection.ungrab_button(button, self.root, modifiers);
        }
        let _ = self.connection.flush();
    }
}

/// Which keycodes are modifier keys, from each keycode's first keysym.
/// AltGr (`ISO_Level3_Shift`) is the right Alt.
fn modifier_keycodes(connection: &RustConnection) -> Result<[Option<Key>; 256], String> {
    let setup = connection.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let reply = connection
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    let mut keys = [None; 256];
    let per_keycode = usize::from(reply.keysyms_per_keycode.max(1));
    for (offset, keysyms) in reply.keysyms.chunks(per_keycode).enumerate() {
        let key = keysyms.iter().find_map(|&keysym| modifier_keysym(keysym));
        if let Some(slot) = keys.get_mut(usize::from(min) + offset) {
            *slot = key;
        }
    }
    Ok(keys)
}

fn modifier_keysym(keysym: u32) -> Option<Key> {
    use Hand::{Left, Right};
    use Modifier::*;
    Some(match keysym {
        0xffe3 => Key::Modifier(Control, Left),
        0xffe4 => Key::Modifier(Control, Right),
        0xffe1 => Key::Modifier(Shift, Left),
        0xffe2 => Key::Modifier(Shift, Right),
        0xffe9 | 0xffe7 => Key::Modifier(Alt, Left),
        0xffea | 0xffe8 | 0xfe03 => Key::Modifier(Alt, Right),
        0xffeb => Key::Modifier(Meta, Left),
        0xffec => Key::Modifier(Meta, Right),
        _ => return None,
    })
}

/// X11 numbers the right button 3 and the middle one 2, and puts the
/// wheel at 4 to 7, so side buttons start at 8.
fn x11_button(number: u8) -> Option<u8> {
    match number {
        1 => Some(1),
        2 => Some(3),
        3 => Some(2),
        4..=32 => Some(number + 4),
        _ => None,
    }
}

fn mouse_number(button: u32) -> Option<u8> {
    match button {
        1 => Some(1),
        2 => Some(3),
        3 => Some(2),
        8..=36 => u8::try_from(button - 4).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_buttons_skip_the_wheel_both_ways() {
        for number in 3..=32 {
            let button = x11_button(number).unwrap();
            assert!(!(4..=7).contains(&button), "{number}");
            assert_eq!(mouse_number(button.into()), Some(number));
        }
        assert_eq!(mouse_number(5), None);
    }
}
