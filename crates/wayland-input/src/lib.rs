//! What Librelog asks a Wayland compositor for itself, over its own
//! connection (its windows run under XWayland): global shortcuts
//! ([`hotkeys`]) and dictated words shown inside a text field ([`typing`]).
//! Both protocols are optional, so every caller has another way. GNOME offers
//! neither, but its text fields talk to IBus, which [`ibus`] does the typing
//! through.

#![cfg(target_os = "linux")]

pub mod hotkeys;
pub mod ibus;
mod protocol;
pub mod typing;
mod wire;

#[cfg(test)]
mod tests;
