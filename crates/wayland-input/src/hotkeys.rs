//! Global shortcuts through `xx-hotkey-v1`, which Hyprland 0.57 and newer
//! offers: the app names the exact keys, one modifier alone included, and the
//! compositor accepts or refuses each. Follows Hex's
//! `src/linux/input/compositor_hotkeys.rs` at f813fc6a (MIT, © 2026
//! Christopher Langton).
//!
//! Nothing outlives the connection, so dropping [`Hotkeys`] frees every key.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};

use crate::protocol::hotkey::xx_hotkey_manager_v1::{Modifiers as Mask, XxHotkeyManagerV1};
use crate::protocol::hotkey::xx_hotkey_v1::{self, XxHotkeyV1};
use crate::wire::{Wire, common_dispatch};

/// How long binding waits for the compositor's answers; a later one still
/// reaches [`Event::Answered`].
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

impl Modifiers {
    fn mask(self) -> Mask {
        [
            (self.shift, Mask::Shift),
            (self.control, Mask::Ctrl),
            (self.alt, Mask::Alt),
            (self.super_key, Mask::Super),
        ]
        .into_iter()
        .filter(|(held, _)| *held)
        .fold(Mask::empty(), |mask, (_, bit)| mask | bit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// The keysym the key types without Shift. A modifier's own keysym is a
    /// tap: it fires once, on release, if nothing else was pressed.
    Key { keysym: u32, modifiers: Modifiers },
    /// A button code as in `wl_pointer.button`.
    Button { code: u32, modifiers: Modifiers },
}

/// One shortcut: any of its triggers presses it.
#[derive(Clone, Debug)]
pub struct Hotkey {
    pub id: String,
    pub description: String,
    pub triggers: Vec<Trigger>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Bound,
    Refused,
}

pub type Answers = HashMap<String, Answer>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Pressed(String),
    Released(String),
    /// The compositor changed its mind about a shortcut.
    Answered(Answers),
    /// The compositor went away; every key was released first.
    Ended,
}

/// Whether the compositor offers the protocol.
pub fn offered() -> bool {
    let Ok(connection) = Connection::connect_to_env() else {
        return false;
    };
    Wire::<State>::open(connection).is_ok_and(|wire| {
        wire.globals.contents().with_list(|globals| {
            globals
                .iter()
                .any(|global| global.interface == XxHotkeyManagerV1::interface().name)
        })
    })
}

/// Bound shortcuts, until dropped.
pub struct Hotkeys {
    stop: UnixStream,
    thread: Option<JoinHandle<()>>,
}

impl Hotkeys {
    /// Binds `hotkeys` and calls `on_event`, from a thread of its own, for
    /// what happens to them.
    pub fn bind(
        app_id: &str,
        hotkeys: Vec<Hotkey>,
        on_event: impl FnMut(Event) + Send + 'static,
    ) -> Result<(Self, Answers), String> {
        let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
        Self::bind_on(connection, app_id, hotkeys, on_event)
    }

    pub(crate) fn bind_on(
        connection: Connection,
        app_id: &str,
        hotkeys: Vec<Hotkey>,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> Result<(Self, Answers), String> {
        let (stop, stopped) = UnixStream::pair().map_err(|error| error.to_string())?;
        let (ready, started) = mpsc::sync_channel(1);
        let app_id = app_id.to_owned();
        let thread = std::thread::Builder::new()
            .name("wayland-hotkeys".into())
            .spawn(move || {
                let mut wire = match open(connection, &app_id, &hotkeys) {
                    Ok(opened) => opened,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let mut state = State::new(&hotkeys);
                if let Err(error) = settle(&mut wire, &mut state) {
                    let _ = ready.send(Err(error));
                    return;
                }
                let mut told = state.answers();
                if ready.send(Ok(told.clone())).is_err() {
                    return;
                }
                let ended = loop {
                    for event in std::mem::take(&mut state.events) {
                        on_event(event);
                    }
                    let answers = state.answers();
                    if answers != told {
                        told.clone_from(&answers);
                        on_event(Event::Answered(answers));
                    }
                    match wire.wait(&mut state, IDLE, Some(stopped.as_fd())) {
                        Ok(false) => {}
                        Ok(true) => break false,
                        Err(_) => break true,
                    }
                };
                for id in state.release_all() {
                    on_event(Event::Released(id));
                }
                if ended {
                    on_event(Event::Ended);
                }
            })
            .map_err(|error| error.to_string())?;
        match started.recv() {
            Ok(Ok(answers)) => Ok((
                Self {
                    stop,
                    thread: Some(thread),
                },
                answers,
            )),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("the shortcuts thread stopped".into()),
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        let _ = self.stop.write_all(&[1]);
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != std::thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

fn open(connection: Connection, app_id: &str, hotkeys: &[Hotkey]) -> Result<Wire<State>, String> {
    let wire = Wire::<State>::open(connection)?;
    let handle = wire.queue.handle();
    let manager: XxHotkeyManagerV1 = wire
        .globals
        .bind(&handle, 1..=1, ())
        .map_err(|error| error.to_string())?;
    manager.set_app_id(app_id.to_owned());
    for (index, (hotkey, trigger)) in slots(hotkeys).enumerate() {
        let object = manager.create_hotkey(&handle, index);
        object.set_description(hotkey.description.clone());
        match trigger {
            Trigger::Key { keysym, modifiers } => {
                object.set_key_trigger(*keysym, modifiers.mask());
            }
            Trigger::Button { code, modifiers } => {
                object.set_button_trigger(*code, modifiers.mask());
            }
        }
        object.commit();
    }
    Ok(wire)
}

/// Every trigger with its shortcut, in the order their objects are made.
fn slots(hotkeys: &[Hotkey]) -> impl Iterator<Item = (&Hotkey, &Trigger)> {
    hotkeys
        .iter()
        .flat_map(|hotkey| hotkey.triggers.iter().map(move |trigger| (hotkey, trigger)))
}

fn settle(wire: &mut Wire<State>, state: &mut State) -> Result<(), String> {
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    while state.slots.iter().any(|slot| slot.answer.is_none()) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        wire.wait(state, left, None)?;
    }
    Ok(())
}

struct Slot {
    id: String,
    answer: Option<Answer>,
    held: bool,
}

struct State {
    synced: bool,
    slots: Vec<Slot>,
    events: Vec<Event>,
}

impl State {
    fn new(hotkeys: &[Hotkey]) -> Self {
        Self {
            synced: false,
            slots: slots(hotkeys)
                .map(|(hotkey, _)| Slot {
                    id: hotkey.id.clone(),
                    answer: None,
                    held: false,
                })
                .collect(),
            events: Vec::new(),
        }
    }

    /// A shortcut is bound once one of its triggers is.
    fn answers(&self) -> Answers {
        let mut answers = Answers::new();
        for slot in &self.slots {
            let answer = slot.answer.unwrap_or(Answer::Refused);
            let known = answers.entry(slot.id.clone()).or_insert(answer);
            if answer == Answer::Bound {
                *known = answer;
            }
        }
        answers
    }

    fn held(&self, id: &str) -> bool {
        self.slots.iter().any(|slot| slot.held && slot.id == id)
    }

    fn set_held(&mut self, index: usize, held: bool) {
        let id = self.slots[index].id.clone();
        let before = self.held(&id);
        self.slots[index].held = held;
        let after = self.held(&id);
        if before != after {
            self.events.push(if after {
                Event::Pressed(id)
            } else {
                Event::Released(id)
            });
        }
    }

    fn release_all(&mut self) -> HashSet<String> {
        self.slots
            .iter_mut()
            .filter_map(|slot| std::mem::take(&mut slot.held).then(|| slot.id.clone()))
            .collect()
    }
}

common_dispatch!(State);
delegate_noop!(State: ignore XxHotkeyManagerV1);

impl Dispatch<XxHotkeyV1, usize> for State {
    fn event(
        state: &mut Self,
        hotkey: &XxHotkeyV1,
        event: xx_hotkey_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let index = *index;
        match event {
            xx_hotkey_v1::Event::Bound => state.slots[index].answer = Some(Answer::Bound),
            xx_hotkey_v1::Event::Denied { .. } => {
                state.slots[index].answer = Some(Answer::Refused);
            }
            xx_hotkey_v1::Event::Revoked { .. } => {
                state.slots[index].answer = Some(Answer::Refused);
                state.set_held(index, false);
                // The object is spent, and the protocol forbids asking for
                // the same keys again on our own.
                hotkey.destroy();
            }
            xx_hotkey_v1::Event::Triggered { .. } => state.set_held(index, true),
            xx_hotkey_v1::Event::Released { .. } => state.set_held(index, false),
        }
    }
}
