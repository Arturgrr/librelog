use std::sync::RwLock;

pub use anlg_audio::{SpeakerSourceKind, SpeakerSourceOption};

/// Where a meeting takes the computer's audio from. Read when capture starts,
/// so a change applies to the next recording.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SpeakerSource {
    /// Everything the computer plays (on Linux and Windows, the output a
    /// meeting app is playing to, else the default one).
    #[default]
    System,
    /// One output device, by its platform id (a PipeWire/PulseAudio sink name).
    Device(String),
    /// What one app plays, by its application name.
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
}

static SOURCE: RwLock<SpeakerSource> = RwLock::new(SpeakerSource::System);

pub fn set_speaker_source(source: SpeakerSource) {
    *SOURCE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = source;
}

pub fn speaker_source() -> SpeakerSource {
    SOURCE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_setting_value() {
        assert_eq!(SpeakerSource::parse(""), SpeakerSource::System);
        assert_eq!(
            SpeakerSource::parse("device:alsa_output.usb"),
            SpeakerSource::Device("alsa_output.usb".into())
        );
        assert_eq!(
            SpeakerSource::parse("app: Firefox "),
            SpeakerSource::App("Firefox".into())
        );
        assert_eq!(SpeakerSource::parse("device:"), SpeakerSource::System);
        assert_eq!(SpeakerSource::parse("window:1"), SpeakerSource::System);
    }
}
