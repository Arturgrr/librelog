use std::sync::LazyLock;

use tokio::sync::watch;

pub use anlg_audio::{SpeakerSourceKind, SpeakerSourceOption};

/// Where a meeting takes the computer's audio from. A running recording moves
/// to a new choice as soon as it is made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SpeakerSource {
    /// Everything the computer plays (on Linux and Windows, the output a
    /// meeting app is playing to, else the default one).
    #[default]
    System,
    /// One output device, by its platform id (a PipeWire/PulseAudio sink name,
    /// a Core Audio UID, a WASAPI endpoint id).
    Device(String),
    /// What one app plays, by its application name (its bundle id on macOS).
    App(String),
}

impl SpeakerSource {
    /// Reads the setting's form: empty for the whole system, `device:<id>` or
    /// `app:<name>`. Anything else is the whole system, so a value saved by a
    /// newer build never stops a recording.
    pub fn parse(value: &str) -> Self {
        let value = value.trim();
        if let Some(id) = value.strip_prefix("device:").map(str::trim)
            && !id.is_empty()
        {
            return Self::Device(id.to_string());
        }
        if let Some(name) = value.strip_prefix("app:").map(str::trim)
            && !name.is_empty()
        {
            return Self::App(name.to_string());
        }
        Self::System
    }

    /// The setting's form of this source, as [`Self::parse`] reads it.
    pub fn value(&self) -> String {
        match self {
            Self::System => String::new(),
            Self::Device(id) => format!("device:{id}"),
            Self::App(name) => format!("app:{name}"),
        }
    }
}

/// How macOS captures what the computer plays. The other platforms have one
/// way and ignore it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SystemAudioBackend {
    /// A Core Audio process tap, which asks only for the system audio permission.
    #[default]
    CoreAudio,
    /// ScreenCaptureKit, which asks for Screen Recording. The way out on Macs
    /// where the tap delivers only silence.
    ScreenCaptureKit,
}

impl SystemAudioBackend {
    pub fn parse(value: &str) -> Self {
        match value {
            "screen-capture-kit" => Self::ScreenCaptureKit,
            _ => Self::CoreAudio,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpeakerConfig {
    pub source: SpeakerSource,
    pub backend: SystemAudioBackend,
}

static CONFIG: LazyLock<watch::Sender<SpeakerConfig>> =
    LazyLock::new(|| watch::Sender::new(SpeakerConfig::default()));

fn update_config(update: impl FnOnce(&mut SpeakerConfig)) {
    CONFIG.send_if_modified(|config| {
        let before = config.clone();
        update(config);
        *config != before
    });
}

pub fn set_speaker_source(source: SpeakerSource) {
    update_config(|config| config.source = source);
}

pub fn set_system_audio_backend(backend: SystemAudioBackend) {
    update_config(|config| config.backend = backend);
}

pub(crate) fn speaker_config() -> SpeakerConfig {
    CONFIG.borrow().clone()
}

pub(crate) fn subscribe_speaker_config() -> watch::Receiver<SpeakerConfig> {
    CONFIG.subscribe()
}

/// Decides when a recording reopens its chosen source: when it went away (to
/// record everything instead), came back, or now plays through other streams
/// or processes. Going away has to last for a few checks, so an app reopening
/// its stream does not bring every other sound into the recording.
#[derive(Default)]
pub(crate) struct SourceFollower {
    disagreements: u8,
}

const CHECKS_BEFORE_FALLBACK: u8 = 3;
const CHECKS_BEFORE_FOLLOWING: u8 = 2;

impl SourceFollower {
    /// `open` and `now` say what the source was when the stream opened and what
    /// it is now, none while it cannot be found. True means reopen the stream.
    pub fn observe(&mut self, open: Option<&str>, now: Option<&str>) -> bool {
        if open == now {
            self.disagreements = 0;
            return false;
        }
        self.disagreements = self.disagreements.saturating_add(1);
        let needed = match (open, now) {
            (None, _) => 1,
            (Some(_), Some(_)) => CHECKS_BEFORE_FOLLOWING,
            (Some(_), None) => CHECKS_BEFORE_FALLBACK,
        };
        if self.disagreements < needed {
            return false;
        }
        self.disagreements = 0;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_value_round_trips_and_an_unknown_one_records_everything() {
        for (value, source) in [
            ("", SpeakerSource::System),
            (
                "device:alsa_output.usb",
                SpeakerSource::Device("alsa_output.usb".into()),
            ),
            ("app:Firefox", SpeakerSource::App("Firefox".into())),
        ] {
            assert_eq!(SpeakerSource::parse(value), source);
            assert_eq!(source.value(), value);
        }
        assert_eq!(SpeakerSource::parse("device:"), SpeakerSource::System);
        assert_eq!(SpeakerSource::parse("window:1"), SpeakerSource::System);
    }

    #[test]
    fn a_source_that_goes_away_falls_back_only_once_it_stays_away_and_returns_at_once() {
        let mut follower = SourceFollower::default();
        assert!(!follower.observe(Some("1"), None));
        assert!(!follower.observe(Some("1"), None));
        assert!(!follower.observe(Some("1"), Some("1")));
        assert!(!follower.observe(Some("1"), None));
        assert!(!follower.observe(Some("1"), None));
        assert!(follower.observe(Some("1"), None));
        assert!(!follower.observe(None, None));
        assert!(follower.observe(None, Some("2")));
    }

    #[test]
    fn an_app_that_restarts_is_followed_to_its_new_process() {
        let mut follower = SourceFollower::default();
        assert!(!follower.observe(Some("1"), Some("2")));
        assert!(follower.observe(Some("1"), Some("2")));
    }
}
