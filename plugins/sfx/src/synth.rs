//! The "Rise and fall" set: Librelog's own short tones, made here rather
//! than taken from a recording. Start rises a fifth, stop falls back, done is
//! a soft major third, cancel a short low blip and error two low notes.

use std::sync::LazyLock;

use crate::DictationCue;

const SAMPLE_RATE: u32 = 44_100;

/// One note: its pitch, when it starts and how long it rings, in seconds.
struct Note {
    hz: f32,
    at: f32,
    length: f32,
}

fn notes(cue: DictationCue) -> &'static [Note] {
    match cue {
        DictationCue::Start => &[
            Note {
                hz: 523.25,
                at: 0.0,
                length: 0.09,
            },
            Note {
                hz: 783.99,
                at: 0.07,
                length: 0.14,
            },
        ],
        DictationCue::Stop => &[
            Note {
                hz: 783.99,
                at: 0.0,
                length: 0.09,
            },
            Note {
                hz: 523.25,
                at: 0.07,
                length: 0.14,
            },
        ],
        DictationCue::Done => &[
            Note {
                hz: 659.25,
                at: 0.0,
                length: 0.08,
            },
            Note {
                hz: 830.61,
                at: 0.06,
                length: 0.16,
            },
        ],
        DictationCue::Cancel => &[Note {
            hz: 392.0,
            at: 0.0,
            length: 0.12,
        }],
        DictationCue::Error => &[
            Note {
                hz: 311.13,
                at: 0.0,
                length: 0.12,
            },
            Note {
                hz: 261.63,
                at: 0.14,
                length: 0.18,
            },
        ],
    }
}

/// A 16-bit mono WAV file of the cue's notes, each with a quick attack and an
/// exponential decay so it never clicks.
fn render(cue: DictationCue) -> Vec<u8> {
    let notes = notes(cue);
    let end = notes.iter().map(|n| n.at + n.length).fold(0.0, f32::max) + 0.02;
    let frames = (end * SAMPLE_RATE as f32) as usize;
    let mut samples = vec![0f32; frames];
    for note in notes {
        let start = (note.at * SAMPLE_RATE as f32) as usize;
        let length = (note.length * SAMPLE_RATE as f32) as usize;
        for i in 0..length.min(frames.saturating_sub(start)) {
            let t = i as f32 / SAMPLE_RATE as f32;
            let attack = (t / 0.005).min(1.0);
            let decay = (-t * 5.0 / note.length).exp();
            let tone = (std::f32::consts::TAU * note.hz * t).sin()
                + 0.25 * (std::f32::consts::TAU * note.hz * 2.0 * t).sin();
            samples[start + i] += 0.3 * attack * decay * tone;
        }
    }
    wav(&samples)
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

static START: LazyLock<Vec<u8>> = LazyLock::new(|| render(DictationCue::Start));
static STOP: LazyLock<Vec<u8>> = LazyLock::new(|| render(DictationCue::Stop));
static DONE: LazyLock<Vec<u8>> = LazyLock::new(|| render(DictationCue::Done));
static CANCEL: LazyLock<Vec<u8>> = LazyLock::new(|| render(DictationCue::Cancel));
static ERROR: LazyLock<Vec<u8>> = LazyLock::new(|| render(DictationCue::Error));

/// The set's WAV file for `cue`, made once.
pub(crate) fn rise_fall(cue: DictationCue) -> &'static [u8] {
    match cue {
        DictationCue::Start => &START,
        DictationCue::Stop => &STOP,
        DictationCue::Done => &DONE,
        DictationCue::Cancel => &CANCEL,
        DictationCue::Error => &ERROR,
    }
}
