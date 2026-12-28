//! Dictation's sounds: a cue for each moment of a dictation, from the sound
//! set chosen in Settings. Every sound opens the default output only while
//! it plays, so an idle app holds no output stream and never keeps the
//! computer awake. The sets other than Librelog's are Hex's, level-matched
//! to Librelog's own start and stop sounds.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use crate::speaker::{SoundControl, to_speaker};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum SoundSet {
    /// The start and stop sounds Librelog has always played, and nothing for
    /// the other moments.
    Librelog,
    /// Hex's original two clicks and swish; no done or error sound.
    Classic,
    Kalimba,
    Click,
    Soft,
    Wood,
    Analog,
    /// Librelog's own tones, rising to start and falling to stop.
    RiseFall,
    /// The person's own sound files, one per moment.
    Custom,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum DictationCue {
    Start,
    Stop,
    /// The dictation was inserted.
    Done,
    Error,
    Cancel,
}

/// A sound's encoded file: built in, or one the person chose.
#[derive(Clone)]
pub(crate) enum SoundBytes {
    Static(&'static [u8]),
    Shared(Arc<[u8]>),
}

impl AsRef<[u8]> for SoundBytes {
    fn as_ref(&self) -> &[u8] {
        match self {
            SoundBytes::Static(bytes) => bytes,
            SoundBytes::Shared(bytes) => bytes,
        }
    }
}

pub(crate) struct CueSound {
    pub(crate) bytes: SoundBytes,
    /// Silence the file opens with, skipped so the cue sounds when asked for.
    pub(crate) lead_in: Duration,
}

macro_rules! set_sound {
    ($set:literal, $cue:literal) => {
        Some(CueSound {
            bytes: SoundBytes::Static(include_bytes!(concat!(
                "../sounds/sets/",
                $set,
                "/",
                $cue,
                ".ogg"
            ))),
            lead_in: Duration::ZERO,
        })
    };
}

macro_rules! full_set {
    ($set:literal, $cue:expr) => {
        match $cue {
            DictationCue::Start => set_sound!($set, "start"),
            DictationCue::Stop => set_sound!($set, "stop"),
            DictationCue::Done => set_sound!($set, "done"),
            DictationCue::Error => set_sound!($set, "error"),
            DictationCue::Cancel => set_sound!($set, "cancel"),
        }
    };
}

/// The sound `set` plays for `cue`, or `None` when it has none.
pub(crate) fn cue_sound(set: SoundSet, cue: DictationCue) -> Option<CueSound> {
    match set {
        // These open with about 90 ms and 60 ms of silence.
        SoundSet::Librelog => match cue {
            DictationCue::Start => Some(CueSound {
                bytes: SoundBytes::Static(include_bytes!("../sounds/start_recording.ogg")),
                lead_in: Duration::from_millis(90),
            }),
            DictationCue::Stop => Some(CueSound {
                bytes: SoundBytes::Static(include_bytes!("../sounds/stop_recording.ogg")),
                lead_in: Duration::from_millis(60),
            }),
            DictationCue::Done | DictationCue::Error | DictationCue::Cancel => None,
        },
        SoundSet::Classic => match cue {
            DictationCue::Start => set_sound!("classic", "start"),
            DictationCue::Stop => set_sound!("classic", "stop"),
            DictationCue::Cancel => set_sound!("classic", "cancel"),
            DictationCue::Done | DictationCue::Error => None,
        },
        SoundSet::Kalimba => full_set!("kalimba", cue),
        SoundSet::Click => full_set!("click", cue),
        SoundSet::Soft => full_set!("soft", cue),
        SoundSet::Wood => full_set!("wood", cue),
        SoundSet::Analog => full_set!("analog", cue),
        SoundSet::RiseFall => Some(CueSound {
            bytes: SoundBytes::Static(crate::synth::rise_fall(cue)),
            lead_in: Duration::ZERO,
        }),
        SoundSet::Custom => CUSTOM
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&cue)
            .map(|bytes| CueSound {
                bytes: SoundBytes::Shared(bytes.clone()),
                lead_in: Duration::ZERO,
            }),
    }
}

/// The person's own sounds, by moment, for the Custom set.
static CUSTOM: LazyLock<Mutex<HashMap<DictationCue, Arc<[u8]>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A sound file larger than this is refused: a cue is a second or two.
pub const MAX_CUSTOM_SOUND_BYTES: u64 = 5 * 1024 * 1024;

/// Loads the person's sound for `cue` from `path`, or clears it when `None`.
/// A file that is too large or doesn't decode as audio is refused.
pub fn set_custom_sound(cue: DictationCue, path: Option<&std::path::Path>) -> Result<(), String> {
    let mut custom = CUSTOM.lock().unwrap_or_else(|error| error.into_inner());
    let Some(path) = path else {
        custom.remove(&cue);
        return Ok(());
    };
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_CUSTOM_SOUND_BYTES {
        return Err("This sound file is larger than 5 MB.".into());
    }
    let bytes: Arc<[u8]> = std::fs::read(path).map_err(|e| e.to_string())?.into();
    rodio::Decoder::try_from(std::io::Cursor::new(SoundBytes::Shared(bytes.clone())))
        .map_err(|_| "This file isn't a sound Librelog can play.".to_string())?;
    custom.insert(cue, bytes);
    Ok(())
}

/// Where dictation's sounds play: an output by name, or the default one.
static OUTPUT: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

pub fn set_output(name: Option<String>) {
    *OUTPUT.lock().unwrap_or_else(|error| error.into_inner()) =
        name.filter(|name| !name.trim().is_empty());
}

fn output() -> Option<String> {
    OUTPUT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

fn level(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

static PLAYING: LazyLock<Mutex<HashMap<DictationCue, Sender<SoundControl>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Plays `cue` from `set` at `volume` (0 to 1), replacing the same cue still
/// sounding. `None` when the set has no sound for it or the volume is zero;
/// otherwise the receiver hears once it plays, and closes if it never will.
pub fn play_cue(set: SoundSet, cue: DictationCue, volume: f32) -> Option<Receiver<()>> {
    let volume = level(volume);
    let sound = cue_sound(set, cue).filter(|_| volume > 0.0)?;
    let (control, started) = to_speaker(sound.bytes, false, volume, sound.lead_in, output());
    let previous = PLAYING
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(cue, control);
    if let Some(previous) = previous {
        let _ = previous.send(SoundControl::Stop);
    }
    Some(started)
}

/// When a preview plays each cue: a short dictation's start, its stop a
/// moment of speaking later, and its done once it is transcribed.
const PREVIEW: [(DictationCue, Duration); 3] = [
    (DictationCue::Start, Duration::ZERO),
    (DictationCue::Stop, Duration::from_millis(1_400)),
    (DictationCue::Done, Duration::from_millis(2_100)),
];

static PREVIEWS: AtomicU64 = AtomicU64::new(0);

/// Plays a short dictation's sounds from `set`, ending any earlier preview.
pub fn preview(set: SoundSet, volume: f32) {
    let preview = PREVIEWS.fetch_add(1, Ordering::AcqRel) + 1;
    std::thread::spawn(move || {
        let mut elapsed = Duration::ZERO;
        for (cue, at) in PREVIEW {
            std::thread::sleep(at.saturating_sub(elapsed));
            elapsed = at;
            if PREVIEWS.load(Ordering::Acquire) != preview {
                return;
            }
            play_cue(set, cue, volume);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETS: [SoundSet; 8] = [
        SoundSet::Librelog,
        SoundSet::Classic,
        SoundSet::Kalimba,
        SoundSet::Click,
        SoundSet::Soft,
        SoundSet::Wood,
        SoundSet::Analog,
        SoundSet::RiseFall,
    ];
    const CUES: [DictationCue; 5] = [
        DictationCue::Start,
        DictationCue::Stop,
        DictationCue::Done,
        DictationCue::Error,
        DictationCue::Cancel,
    ];

    #[test]
    fn every_set_answers_start_and_stop_with_a_sound_that_decodes() {
        for set in SETS {
            for cue in CUES {
                let Some(sound) = cue_sound(set, cue) else {
                    assert!(
                        !matches!(cue, DictationCue::Start | DictationCue::Stop),
                        "{set:?} has no {cue:?} sound"
                    );
                    continue;
                };
                let decoder = rodio::Decoder::try_from(std::io::Cursor::new(sound.bytes.clone()))
                    .unwrap_or_else(|error| panic!("{set:?} {cue:?}: {error}"));
                assert!(decoder.count() > 0, "{set:?} {cue:?} is empty");
            }
        }
    }

    #[test]
    fn nothing_plays_at_zero_volume_or_for_a_cue_the_set_lacks() {
        assert!(play_cue(SoundSet::Kalimba, DictationCue::Start, 0.0).is_none());
        assert!(play_cue(SoundSet::Librelog, DictationCue::Done, 1.0).is_none());
    }

    #[test]
    fn a_custom_sound_must_decode_and_can_be_cleared() {
        let dir = std::env::temp_dir().join(format!("sfx-custom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.ogg");
        std::fs::write(&bad, b"not audio").unwrap();
        assert!(set_custom_sound(DictationCue::Cancel, Some(&bad)).is_err());

        let good = dir.join("good.wav");
        std::fs::write(&good, crate::synth::rise_fall(DictationCue::Start)).unwrap();
        set_custom_sound(DictationCue::Cancel, Some(&good)).unwrap();
        assert!(cue_sound(SoundSet::Custom, DictationCue::Cancel).is_some());
        set_custom_sound(DictationCue::Cancel, None).unwrap();
        assert!(cue_sound(SoundSet::Custom, DictationCue::Cancel).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
