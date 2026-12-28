//! The sounds of dictation: a cue for each of its moments, in the set the person chose.

mod cues;
pub mod speaker;
mod synth;

pub use cues::{DictationCue, SoundSet, play_cue, preview, set_custom_sound, set_output};
