//! The app's end of the bridge to Librelog's browser extension. The browser
//! starts `crates/chrome-native-host`, which reaches this loopback listener
//! with the secret of this run. This module owns who may connect and what a
//! message may hold; `apps/desktop/src/stt/browser-meeting` decides what it
//! does. The message set follows Anarlog's browser meeting protocol (MIT,
//! Copyright (c) Fastrepl, Inc., revision
//! 4fa90060c3a145092b7c0438e374c66e873c5415).

pub(crate) mod commands;
mod protocol;
mod register;
mod server;

pub use protocol::{
    BrowserMeetingCue, BrowserMeetingEvent, BrowserMeetingMessage, BrowserMeetingPerson,
    BrowserMeetingReceived, BrowserMeetingStatus,
};
pub(crate) use server::BrowserMeeting;
