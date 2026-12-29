use crate::{
    error::Error,
    types::{HotKey, Options},
};

#[cfg(target_os = "macos")]
pub use self::macos::Handler;

#[cfg(not(target_os = "macos"))]
pub use self::stub::Handler;

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        sync::{Arc, Mutex, atomic::AtomicBool},
        time::Duration,
    };

    use std::time::Instant;

    use anlg_shortcut_macos as sm;

    use super::{Error, HotKey, Options};
    use crate::Shortcuts;
    use crate::chord::{Chord, Chords, Hand, Key, Modifier as ChordModifier};
    use crate::press::Input;
    use crate::types::Modifier;

    pub struct Handler {
        listener: Mutex<Option<sm::Listener>>,
        caps_lock: Mutex<Option<Arc<sm::CapsLock>>>,
    }

    impl Handler {
        pub fn new() -> Self {
            Self {
                listener: Mutex::new(None),
                caps_lock: Mutex::new(None),
            }
        }

        pub fn register(
            &self,
            shortcuts: Shortcuts,
            hotkey: HotKey,
            options: Options,
        ) -> Result<(), Error> {
            self.register_triggers(
                shortcuts,
                vec![(
                    0,
                    sm::Trigger::HotKey {
                        hotkey: convert_hotkey(&hotkey),
                        options: convert_options(options),
                    },
                )],
                Vec::new(),
                None,
                Arc::new(AtomicBool::new(false)),
            )
        }

        /// Replaces the native shortcuts with `triggers`, `chords` and Caps
        /// Lock, all watched by one event tap. Each is paired with its
        /// position in the configured list. Their starts and stops are its
        /// presses and releases, which its mode then reads as every
        /// platform's do ([`crate::press`]).
        pub fn register_triggers(
            &self,
            shortcuts: Shortcuts,
            triggers: Vec<(usize, sm::Trigger)>,
            chords: Vec<(usize, Chord)>,
            caps_lock: Option<usize>,
            active: Arc<AtomicBool>,
        ) -> Result<(), Error> {
            let mut listener = self.listener.lock().unwrap_or_else(|e| e.into_inner());
            listener.take();
            let mut caps = self.caps_lock.lock().unwrap_or_else(|e| e.into_inner());
            caps.take();
            if triggers.is_empty() && chords.is_empty() && caps_lock.is_none() {
                return Ok(());
            }
            let caps_lock = caps_lock.map(|source| (source, Arc::new(sm::CapsLock::start())));
            *caps = caps_lock.as_ref().map(|(_, caps)| caps.clone());
            let (sources, triggers): (Vec<_>, Vec<_>) = triggers.into_iter().unzip();
            let asker = shortcuts.clone();
            let raw_shortcuts = shortcuts.clone();
            let mut chords = Chords::new(chords);
            let mut return_taken = false;
            *listener = Some(
                sm::Listener::start(
                    &triggers,
                    active,
                    move || crate::global::tap_cancels(&asker),
                    move |event| {
                        takes_return(&raw_shortcuts, &mut return_taken, event)
                            || raw(&raw_shortcuts, &mut chords, caps_lock.as_ref(), event)
                    },
                    move |index, out| {
                        let input = match out {
                            sm::Output::StartRecording => Input::Press,
                            sm::Output::StopRecording => Input::Release,
                            sm::Output::Discard => Input::Discard,
                            sm::Output::Joined => Input::Join,
                            sm::Output::Cancel => return crate::press::cancel(&shortcuts),
                        };
                        crate::press::input(&shortcuts, sources[index], input);
                    },
                )
                .map_err(|e| Error::TapStart(e.to_string()))?,
            );
            Ok(())
        }

        pub fn unregister(&self) -> Result<(), Error> {
            self.listener
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            self.caps_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            Ok(())
        }

        /// A dictation records or stopped: Caps Lock's light follows while
        /// Caps Lock is a shortcut.
        pub fn set_recording(&self, recording: bool) {
            if let Some(caps) = &*self.caps_lock.lock().unwrap_or_else(|e| e.into_inner()) {
                caps.set_light(recording);
            }
        }
    }

    /// Whether the event is the Return that ends and sends a dictation, or that press repeating:
    /// neither the focused app nor the chords hear it.
    fn takes_return(shortcuts: &Shortcuts, taken: &mut bool, event: sm::TapEvent) -> bool {
        const RETURN: u16 = 0x24;
        const KEYPAD_ENTER: u16 = 0x4C;
        let sm::TapEvent::Key(key) = event else {
            return false;
        };
        let is_return = |code: Option<u16>| matches!(code, Some(RETURN | KEYPAD_ENTER));
        if is_return(key.released) {
            return std::mem::take(taken);
        }
        if !is_return(key.key) {
            return false;
        }
        if !key.repeat {
            *taken = crate::press::return_pressed(shortcuts);
        }
        *taken
    }

    /// One event tap event for the chords and Caps Lock: whether it is kept
    /// from the focused app. Modifier changes always reach it.
    fn raw(
        shortcuts: &Shortcuts,
        chords: &mut Chords,
        caps_lock: Option<&(usize, Arc<sm::CapsLock>)>,
        event: sm::TapEvent,
    ) -> bool {
        let now = Instant::now();
        let input = |source, input| crate::press::input(shortcuts, source, input);
        match event {
            sm::TapEvent::CapsLock { on } => {
                let Some((source, caps)) = caps_lock else {
                    return false;
                };
                if caps.edge(on) {
                    input(*source, Input::Press);
                    input(*source, Input::Release);
                }
                true
            }
            sm::TapEvent::Mouse { button, down } => {
                let taken = chords.event(Key::Button(button), down, now, input).consume;
                if taken && down {
                    sm::own_presses::note();
                }
                taken
            }
            sm::TapEvent::Key(key) => {
                if let Some(change) = key.modifier_change {
                    let (code, down) = match change {
                        sm::ModifierChange::Down(code) => (code, true),
                        sm::ModifierChange::Up(code) => (code, false),
                    };
                    if let Some(key) = modifier_key(code) {
                        chords.event(key, down, now, input);
                    }
                    false
                } else if let Some(code) = key.key {
                    chords
                        .event(Key::Other(code.into()), true, now, input)
                        .consume
                } else if let Some(code) = key.released {
                    chords.event(Key::Other(code.into()), false, now, input);
                    false
                } else {
                    false
                }
            }
        }
    }

    /// The modifier a `kVK_*` code names; Caps Lock reports its own event.
    fn modifier_key(code: u16) -> Option<Key> {
        use ChordModifier::*;
        use Hand::{Left, Right};
        Some(match code {
            0x3B => Key::Modifier(Control, Left),
            0x3E => Key::Modifier(Control, Right),
            0x3A => Key::Modifier(Alt, Left),
            0x3D => Key::Modifier(Alt, Right),
            0x38 => Key::Modifier(Shift, Left),
            0x3C => Key::Modifier(Shift, Right),
            0x37 => Key::Modifier(Meta, Left),
            0x36 => Key::Modifier(Meta, Right),
            sm::KVK_FUNCTION => Key::Function,
            _ => return None,
        })
    }

    fn convert_hotkey(hotkey: &HotKey) -> sm::HotKey {
        let mut modifiers = sm::Modifiers::empty();
        for m in &hotkey.modifiers {
            modifiers.insert(match m {
                Modifier::Command => sm::Modifier::Command,
                Modifier::RightCommand => sm::Modifier::RightCommand,
                Modifier::Option => sm::Modifier::Option,
                Modifier::Shift => sm::Modifier::Shift,
                Modifier::Control => sm::Modifier::Control,
                Modifier::Fn => sm::Modifier::Fn,
            });
        }
        sm::HotKey::new(hotkey.key, modifiers)
    }

    fn convert_options(options: Options) -> sm::Options {
        sm::Options {
            use_double_tap_only: options.use_double_tap_only,
            double_tap_lock_enabled: options.double_tap_lock_enabled,
            minimum_key_time: Duration::from_millis(options.minimum_key_time_ms),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod stub {
    use std::sync::Mutex;

    use super::{Error, HotKey, Options};
    use crate::Shortcuts;

    /// Holds the native chord backend (Windows' low-level hooks, X11's raw
    /// input) while a chord is a dictation shortcut.
    pub struct Handler {
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        chords: Mutex<Option<crate::native::Hooks>>,
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        chords: Mutex<Option<()>>,
    }

    impl Handler {
        pub fn new() -> Self {
            Self {
                chords: Mutex::new(None),
            }
        }

        /// Replaces the chords the native backend holds; each is paired
        /// with its position in the configured list.
        pub fn register_chords(
            &self,
            shortcuts: Shortcuts,
            chords: Vec<(usize, crate::chord::Chord)>,
        ) -> Result<(), Error> {
            let mut held = self.chords.lock().unwrap_or_else(|e| e.into_inner());
            held.take();
            if chords.is_empty() {
                return Ok(());
            }
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            {
                *held =
                    Some(crate::native::Hooks::start(shortcuts, chords).map_err(Error::Native)?);
                Ok(())
            }
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            {
                let _ = shortcuts;
                Err(Error::Unsupported)
            }
        }

        pub fn register(
            &self,
            _app: Shortcuts,
            _hotkey: HotKey,
            _options: Options,
        ) -> Result<(), Error> {
            Err(Error::Unsupported)
        }

        pub fn unregister(&self) -> Result<(), Error> {
            self.chords.lock().unwrap_or_else(|e| e.into_inner()).take();
            Ok(())
        }
    }
}
