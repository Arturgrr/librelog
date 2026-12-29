//! The plans that write in the place of an API key: the ones that sign in with
//! the browser, and the programs of this computer that have a sign-in of their
//! own.

mod access;
mod callback;
mod credential;
mod oauth;
mod programs;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;

pub use access::{Account, CHATGPT_HEADERS, keep_in};
pub use callback::Callback;
pub use credential::Credential;
pub use oauth::{ByCode, ByDevice, CHATGPT_PORT, Plan, Session, Web, finish, poll, start};
pub use programs::{Apple, Cli, NoPrograms, OnComputer, Standing, ThisComputer, Unavailable};

use std::sync::Arc;

use gpui::{App, Global};

/// What signs in and which programs there are. Nothing by itself, so that no
/// test reaches the real ones.
#[derive(Clone)]
pub struct World {
    pub programs: Arc<dyn OnComputer>,
    /// A made-up server that stands in for the ones that sign in.
    pub instead: Option<String>,
    pub chatgpt_port: u16,
}

impl Default for World {
    fn default() -> Self {
        Self {
            programs: Arc::new(NoPrograms),
            instead: Some("http://127.0.0.1:9".into()),
            chatgpt_port: 0,
        }
    }
}

impl World {
    pub fn real() -> Self {
        Self {
            programs: Arc::new(ThisComputer),
            instead: None,
            chatgpt_port: CHATGPT_PORT,
        }
    }
}

impl Global for World {}

pub fn install(world: World, cx: &mut App) {
    cx.set_global(world);
}

pub fn world(cx: &App) -> World {
    cx.try_global::<World>().cloned().unwrap_or_default()
}

/// What cleans up dictations with a program of the computer.
pub const LOCAL_CLI: &str = "local_cli";
/// Each as `tool` or `tool/model`.
pub const LOCAL_CLI_MODELS: [&str; 3] = ["claude/haiku", "claude", "codex"];
pub const ANTIGRAVITY: &str = "antigravity";
/// Leaves the model to the one chosen in Antigravity.
pub const ANTIGRAVITY_DEFAULT: &str = "default";
pub const APPLE: &str = "apple_foundation";
pub const APPLE_MODEL: &str = "System Language Model";
