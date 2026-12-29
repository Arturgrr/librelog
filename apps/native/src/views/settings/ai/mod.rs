//! The pages that choose the models: which transcribe, which write, and the
//! small ones with one job. Each is an entity that is drawn in any column.

mod choice;
mod connect;
mod connection;
mod intelligence;
pub(crate) mod kit;
mod limits;
mod other;
#[cfg(test)]
mod tests;
mod transcription;

pub use choice::{ModelChoice, Picks, speech_name, speech_offers, text_offers};
pub use intelligence::IntelligencePage;
pub use kit::{matches, select_button};
pub use other::OtherModelsPage;
pub use transcription::TranscriptionPage;
