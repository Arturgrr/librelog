//! Modifier keys while another app holds macOS's Secure Event Input.
//!
//! A password field or a terminal's Secure Keyboard Entry keeps key presses
//! from event taps. Modifier changes usually still arrive, but not on every
//! path, so while secure input is on the tap's thread also reads which
//! modifiers are down and reports the changes the tap missed. Every native
//! shortcut is made of modifiers or mouse buttons, so that is all they need;
//! shortcuts with a key are Carbon hotkeys, which secure input leaves alone.
//!
//! No other key is ever read. A count of key presses, which macOS gives
//! without saying which keys, tells a modifier held for another app's
//! shortcut from one held alone. The idea that shortcuts should outlast secure
//! input follows Hex's `src/suppression/secure_input.rs` (MIT, © 2026
//! Christopher Langton).

use crate::{
    hotkey::{Modifier, Modifiers},
    key_event::{KVK_FUNCTION, KeyEvent, ModifierChange},
};

/// The `kVK_*` code of each modifier key watched, with what it is.
pub const MODIFIER_KEYS: [(u16, Modifier); 9] = [
    (0x3B, Modifier::Control),
    (0x3E, Modifier::Control),
    (0x38, Modifier::Shift),
    (0x3C, Modifier::Shift),
    (0x3A, Modifier::Option),
    (0x3D, Modifier::Option),
    (0x37, Modifier::Command),
    (0x36, Modifier::Command),
    (KVK_FUNCTION, Modifier::Fn),
];
const RIGHT_COMMAND: u16 = 0x36;
/// A key that was pressed but can't be named: past every `kVK_*` code.
const UNKNOWN_KEY: u16 = u16::MAX;

type Down = [bool; MODIFIER_KEYS.len()];

/// Which modifiers were last reported down, by the tap or by reading them.
#[derive(Debug, Default)]
pub struct ModifierWatch {
    reported: Down,
    /// What the last read found, when it differed: a change has to be there
    /// on two reads running, so the tap's own event, a moment behind, wins.
    differing: Option<Down>,
    presses: Option<u32>,
}

impl ModifierWatch {
    /// The tap heard `code` change. False when that was already reported.
    pub fn heard(&mut self, code: u16, down: bool) -> bool {
        let Some(index) = MODIFIER_KEYS.iter().position(|(key, _)| *key == code) else {
            return true;
        };
        std::mem::replace(&mut self.reported[index], down) != down
    }

    /// Secure input is off: the tap hears everything again.
    pub fn rest(&mut self) {
        self.differing = None;
        self.presses = None;
    }

    /// One read of the modifiers down and of how many keys were ever pressed;
    /// returns what the tap should have reported, in order.
    pub fn read(&mut self, down: Down, presses: u32) -> Vec<KeyEvent> {
        let mut events = Vec::new();
        let typed = self.presses.replace(presses).is_some_and(|p| p != presses);
        if down == self.reported {
            self.differing = None;
        } else if self.differing.replace(down) == Some(down) {
            self.differing = None;
            // Releases first, so a modifier swapped for another between two
            // reads never looks like both held.
            for wanted in [false, true] {
                for (index, (code, _)) in MODIFIER_KEYS.iter().enumerate() {
                    if down[index] == wanted && self.reported[index] != wanted {
                        self.reported[index] = wanted;
                        let change = if wanted {
                            ModifierChange::Down(*code)
                        } else {
                            ModifierChange::Up(*code)
                        };
                        events.push(
                            KeyEvent::new(None, self.modifiers()).with_modifier_change(change),
                        );
                    }
                }
            }
        }
        if typed && self.reported.contains(&true) {
            events.push(KeyEvent::new(Some(UNKNOWN_KEY), self.modifiers()));
            events.push(KeyEvent::new(None, self.modifiers()).with_released(UNKNOWN_KEY));
        }
        events
    }

    fn modifiers(&self) -> Modifiers {
        let mut modifiers = Modifiers::empty();
        for ((code, modifier), _) in MODIFIER_KEYS
            .iter()
            .zip(self.reported)
            .filter(|(_, down)| *down)
        {
            modifiers.insert(*modifier);
            if *code == RIGHT_COMMAND {
                modifiers.insert(Modifier::RightCommand);
            }
        }
        modifiers
    }
}
