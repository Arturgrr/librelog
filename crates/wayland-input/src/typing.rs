//! Words shown underlined in the focused text field, as an input method's
//! preedit, and then committed as its text: `input-method-unstable-v2`,
//! which Sway, Hyprland, niri and other wlroots or Smithay compositors offer.
//! The behaviour follows Hex's `src/linux/live_typing.rs` at f813fc6a (MIT,
//! © 2026 Christopher Langton).
//!
//! The seat has one input method. It is taken only while someone dictates,
//! and one that already holds it (such as Fcitx) keeps it.

use std::time::{Duration, Instant};

use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ContentHint, ContentPurpose,
};

use crate::protocol::input_method::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use crate::protocol::input_method::zwp_input_method_v2::{Event, ZwpInputMethodV2};
use crate::wire::{Wire, common_dispatch};

/// A Wayland message carries at most this much text.
pub const MAX_TEXT: usize = 4_000;
const ANSWER_TIMEOUT: Duration = Duration::from_millis(500);
const FIELD_TIMEOUT: Duration = Duration::from_millis(400);

/// The focused text field, held until it takes a text or [`Typing`] drops,
/// which removes what is shown.
pub struct Typing {
    wire: Wire<State>,
    state: State,
    method: ZwpInputMethodV2,
    shown: bool,
}

impl Typing {
    /// Takes the seat's input method, if a text field that isn't a password
    /// has the focus. Blocks for up to a second.
    pub fn begin() -> Result<Self, String> {
        Self::begin_on(Connection::connect_to_env().map_err(|error| error.to_string())?)
    }

    pub(crate) fn begin_on(connection: Connection) -> Result<Self, String> {
        let mut wire = Wire::<State>::open(connection)?;
        let handle = wire.queue.handle();
        let manager: ZwpInputMethodManagerV2 = wire
            .globals
            .bind(&handle, 1..=1, ())
            .map_err(|error| error.to_string())?;
        let seat: WlSeat = wire
            .globals
            .bind(&handle, 1..=1, ())
            .map_err(|error| error.to_string())?;
        let method = manager.get_input_method(&seat, &handle, ());
        let mut state = State::default();
        wire.roundtrip(&mut state, ANSWER_TIMEOUT)?;
        // Compositors such as Sway tell the app of an input method only now,
        // and the field becomes active once the app has answered.
        let deadline = Instant::now() + FIELD_TIMEOUT;
        while !state.active && !state.unavailable {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            wire.wait(&mut state, left, None)?;
        }
        let typing = Self {
            wire,
            state,
            method,
            shown: false,
        };
        typing.usable()?;
        Ok(typing)
    }

    fn usable(&self) -> Result<(), String> {
        let state = &self.state;
        Err(if state.unavailable {
            "another input method is in use"
        } else if state.left {
            "the focus moved to another field"
        } else if !state.active {
            "no text field has the focus"
        } else if state.secret {
            "the field is a password"
        } else {
            return Ok(());
        }
        .into())
    }

    /// Shows `text` in place of what was shown.
    pub fn show(&mut self, text: &str) -> Result<(), String> {
        self.wire.roundtrip(&mut self.state, ANSWER_TIMEOUT)?;
        self.usable()?;
        let line = one_line(text);
        let end = line.len() as i32;
        self.method.set_preedit_string(line, end, end);
        self.method.commit(self.state.done);
        self.shown = true;
        self.flush()
    }

    /// Puts `text` in the field in place of what is shown. `false` when it
    /// didn't, and then nothing is shown any more: the caller inserts it
    /// another way. Only one line goes in like this, as apps disagree on
    /// what a line break committed to a one-line field does.
    pub fn commit(mut self, text: &str) -> bool {
        if text.trim().is_empty() || text.len() > MAX_TEXT || text.contains(['\n', '\r']) {
            return false;
        }
        if self
            .wire
            .roundtrip(&mut self.state, ANSWER_TIMEOUT)
            .and_then(|()| self.usable())
            .is_err()
        {
            return false;
        }
        self.method.set_preedit_string(String::new(), 0, 0);
        self.method.commit_string(text.to_owned());
        self.method.commit(self.state.done);
        if self.flush().is_err() {
            return false;
        }
        self.shown = false;
        true
    }

    fn flush(&self) -> Result<(), String> {
        self.wire
            .connection
            .flush()
            .map_err(|error| error.to_string())
    }
}

impl Drop for Typing {
    fn drop(&mut self) {
        if self.shown && self.usable().is_ok() {
            self.method.set_preedit_string(String::new(), 0, 0);
            self.method.commit(self.state.done);
        }
        self.method.destroy();
        // Handled before the caller inserts anything another way.
        let _ = self.wire.roundtrip(&mut self.state, ANSWER_TIMEOUT);
    }
}

/// `text` on one line, cut where the protocol's message ends.
pub(crate) fn one_line(text: &str) -> String {
    let mut line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.truncate(line.floor_char_boundary(MAX_TEXT));
    line
}

/// What the compositor said of the field; it takes effect with `done`,
/// whose count is the serial of the next commit.
#[derive(Default)]
struct State {
    synced: bool,
    active: bool,
    secret: bool,
    /// The field this began in lost the focus: another one that gains it
    /// is not where the person was dictating.
    left: bool,
    unavailable: bool,
    pending_active: Option<bool>,
    pending_secret: Option<bool>,
    done: u32,
}

common_dispatch!(State);
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore ZwpInputMethodManagerV2);

impl Dispatch<ZwpInputMethodV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodV2,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            Event::Activate => state.pending_active = Some(true),
            Event::Deactivate => {
                state.pending_active = Some(false);
                state.left |= state.active;
            }
            Event::ContentType { hint, purpose } => {
                let hidden =
                    matches!(hint, WEnum::Value(hint) if hint.contains(ContentHint::HiddenText));
                let password = matches!(
                    purpose,
                    WEnum::Value(ContentPurpose::Password | ContentPurpose::Pin)
                );
                state.pending_secret = Some(hidden || password);
            }
            Event::Done => {
                state.done = state.done.wrapping_add(1);
                state.active = state.pending_active.take().unwrap_or(state.active);
                state.secret = state.pending_secret.take().unwrap_or(state.secret);
            }
            Event::Unavailable => state.unavailable = true,
            _ => {}
        }
    }
}
