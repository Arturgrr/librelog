//! How a meeting's transcripts are saved, replaced and kept as versions.

mod batch;
mod versions;

pub use batch::{
    SaveBatchTranscriptOutcome, SaveBatchTranscriptRequest, save_batch_transcript,
    spell_dictionary_terms,
};
pub use versions::{
    clear_session_transcript, expire_session_transcripts, restore_transcript_version,
};
