//! The pages that choose the models: which transcribe, which write, and the
//! small ones with one job. Each is an entity that is drawn in any column.

mod choice;
mod connection;
mod intelligence;
mod kit;
mod limits;
mod other;
#[cfg(test)]
mod tests;
mod transcription;

pub use choice::{ModelChoice, Picks};
pub use intelligence::IntelligencePage;
pub use other::OtherModelsPage;
pub use transcription::TranscriptionPage;
