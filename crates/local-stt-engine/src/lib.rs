//! The speech models that run on this computer: which there are, their
//! downloads, the ones other programs left here, and the servers that
//! transcribe with them. The apps give it a [`Host`].

mod custom_model;
mod download_pollers;
mod engine;
mod error;
mod found_models;
pub mod foundry;
mod hold;
mod model;
mod server;
mod types;

pub use engine::*;
pub use error::*;
pub use found_models::FoundSttModel;
pub use hold::{MAX_HOLD, parse_idle_unload, set_idle_unload};
pub use model::*;
pub use server::{ServerInfo, ServerStatus, ServerType};
pub use types::*;

/// Where the engine remembers the GPUs that failed, and for which version of
/// the app.
pub fn configure(state_dir: Option<&std::path::Path>, app_version: &str) {
    #[cfg(feature = "gguf")]
    anlg_transcribe_gguf::configure(state_dir, app_version);
    #[cfg(not(feature = "gguf"))]
    let _ = (state_dir, app_version);
}
