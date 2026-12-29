//! Asks macOS whether the person at the computer is its owner, with Touch ID
//! or their password. Both functions run on the main thread. Other systems
//! have nothing to ask here.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{authenticate, available};

#[cfg(not(target_os = "macos"))]
pub fn available() -> bool {
    false
}

/// `reply` gets whether it is them, on any thread.
#[cfg(not(target_os = "macos"))]
pub fn authenticate(_reason: &str, reply: impl Fn(bool) + Send + 'static) {
    reply(false);
}
