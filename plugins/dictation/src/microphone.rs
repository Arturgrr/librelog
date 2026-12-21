//! Which microphone a dictation opens: a Bluetooth default gives way to the
//! built-in or wired microphone unless one was chosen
//! ([`anlg_audio_device::choose_input`]).

use std::time::{Duration, Instant};

/// The microphone a dictation records from, and the Bluetooth default it
/// passed over to do so.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MicrophoneChoice {
    /// `None` records from the system default.
    pub device: Option<String>,
    pub passed_over: Option<String>,
}

/// The microphone for `explicit`, the one the person chose if any, or the one chosen for a
/// closed lid while the lid is closed.
pub(crate) fn choose(
    audio: &dyn anlg_audio::AudioProvider,
    explicit: Option<String>,
    avoid_bluetooth: bool,
) -> MicrophoneChoice {
    if let Some(device) = crate::lid::clamshell_microphone(|| audio.list_mic_devices()) {
        return MicrophoneChoice {
            device: Some(device),
            passed_over: None,
        };
    }
    let choice = anlg_audio_device::choose_input(
        explicit,
        avoid_bluetooth,
        anlg_audio_device::bluetooth_default_names,
        || audio.list_mic_devices(),
    );
    MicrophoneChoice {
        device: choice.device,
        passed_over: choice.passed_over,
    }
}

/// Microphones that refused voice processing since it was last turned on:
/// how many times, and when last. They open the normal way until a while
/// later, and for good after a few failures in a row.
static VOICE_PROCESSING_FAILURES: std::sync::Mutex<Vec<(Option<String>, u32, Instant)>> =
    std::sync::Mutex::new(Vec::new());
const VOICE_PROCESSING_RETRY: Duration = Duration::from_secs(30);
const VOICE_PROCESSING_ATTEMPTS: u32 = 3;

/// Voice processing was turned on or off: every microphone may try it again.
pub(crate) fn forget_voice_processing_failures() {
    failures().clear();
}

fn failures() -> std::sync::MutexGuard<'static, Vec<(Option<String>, u32, Instant)>> {
    VOICE_PROCESSING_FAILURES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// Opens `device` for dictation, through the system's voice processing
/// (Voice Isolation on macOS) when `voice_isolation` asks for it, and the
/// normal way when that is off, unavailable or fails.
pub(crate) fn open(
    audio: &dyn anlg_audio::AudioProvider,
    device: Option<String>,
    sample_rate: u32,
    chunk_size: usize,
    voice_isolation: bool,
) -> Result<anlg_audio::CaptureStream, anlg_audio::Error> {
    open_at(
        audio,
        device,
        sample_rate,
        chunk_size,
        voice_isolation,
        Instant::now(),
    )
}

fn open_at(
    audio: &dyn anlg_audio::AudioProvider,
    device: Option<String>,
    sample_rate: u32,
    chunk_size: usize,
    voice_isolation: bool,
    now: Instant,
) -> Result<anlg_audio::CaptureStream, anlg_audio::Error> {
    let may_try = || {
        failures()
            .iter()
            .find(|(failed, ..)| *failed == device)
            .is_none_or(|(_, count, last)| {
                *count < VOICE_PROCESSING_ATTEMPTS
                    && now.saturating_duration_since(*last) >= VOICE_PROCESSING_RETRY
            })
    };
    if voice_isolation && may_try() {
        match audio.open_voice_processing_mic_capture(device.clone(), sample_rate, chunk_size) {
            Ok(stream) => {
                failures().retain(|(failed, ..)| *failed != device);
                return Ok(stream);
            }
            Err(error) => {
                tracing::warn!(%error, "voice processing failed; using the microphone as it is");
                let mut failures = failures();
                match failures.iter_mut().find(|(failed, ..)| *failed == device) {
                    Some((_, count, last)) => {
                        *count += 1;
                        *last = now;
                    }
                    None => failures.push((device.clone(), 1, now)),
                }
            }
        }
    }
    audio.open_mic_capture(device, sample_rate, chunk_size)
}

/// What a microphone that would not open failed with. Windows reports one
/// another app took in exclusive mode as AUDCLNT_E_DEVICE_IN_USE, which says
/// nothing to a person, so that one names the apps using the microphone.
pub(crate) fn open_error(error: anlg_audio::Error) -> crate::error::Error {
    let message = error.to_string();
    if held_exclusively(&message) {
        crate::error::Error::MicrophoneExclusive(apps_using_microphone())
    } else {
        crate::error::Error::Capture(message)
    }
}

/// AUDCLNT_E_DEVICE_IN_USE, as cpal and the wasapi crate print it.
fn held_exclusively(message: &str) -> bool {
    message.to_ascii_lowercase().contains("0x8889000a")
}

#[cfg(target_os = "windows")]
fn apps_using_microphone() -> Vec<String> {
    match anlg_detect::list_mic_using_apps() {
        Ok(apps) => apps.into_iter().map(|app| app.name).collect(),
        Err(error) => {
            tracing::warn!(%error, "could not tell which apps use the microphone");
            Vec::new()
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn apps_using_microphone() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use anlg_audio::{AudioProvider, CaptureConfig, CaptureStream, Error};

    use super::*;

    /// Voice processing fails on its first attempt only.
    #[derive(Default)]
    struct FlakyVoiceProcessing {
        attempts: AtomicUsize,
    }

    impl AudioProvider for FlakyVoiceProcessing {
        fn open_capture(&self, _config: CaptureConfig) -> Result<CaptureStream, Error> {
            unreachable!()
        }

        fn open_speaker_capture(
            &self,
            _sample_rate: u32,
            _chunk_size: usize,
        ) -> Result<CaptureStream, Error> {
            unreachable!()
        }

        fn open_mic_capture(
            &self,
            _device: Option<String>,
            _sample_rate: u32,
            _chunk_size: usize,
        ) -> Result<CaptureStream, Error> {
            Err(Error::MicOpenFailed)
        }

        fn open_voice_processing_mic_capture(
            &self,
            _device: Option<String>,
            _sample_rate: u32,
            _chunk_size: usize,
        ) -> Result<CaptureStream, Error> {
            if self.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(Error::MicStreamSetupFailed);
            }
            Ok(CaptureStream::new(futures_util::stream::empty()))
        }

        fn default_device_name(&self) -> String {
            unreachable!()
        }

        fn list_mic_devices(&self) -> Vec<String> {
            unreachable!()
        }

        fn play_silence(&self) -> std::sync::mpsc::Sender<()> {
            unreachable!()
        }

        fn play_bytes(&self, _bytes: &'static [u8]) -> std::sync::mpsc::Sender<()> {
            unreachable!()
        }

        fn probe_mic(&self, _device: Option<String>) -> Result<(), Error> {
            unreachable!()
        }

        fn probe_speaker(&self) -> Result<(), Error> {
            unreachable!()
        }
    }

    #[test]
    fn a_microphone_held_in_exclusive_mode_is_told_apart() {
        let held = anlg_audio::Error::MicStreamInitializationFailed(
            "A backend-specific error has occurred: The device is in use. (0x8889000A)".into(),
        );
        assert!(matches!(
            open_error(held),
            crate::error::Error::MicrophoneExclusive(_)
        ));
        assert!(matches!(
            open_error(anlg_audio::Error::NoInputDevice),
            crate::error::Error::Capture(_)
        ));
    }

    #[test]
    fn the_exclusive_mode_error_names_the_apps_holding_the_microphone() {
        assert_eq!(
            crate::error::Error::MicrophoneExclusive(vec!["Audacity".into(), "OBS".into()])
                .to_string(),
            "the microphone is held in exclusive mode by another app: Audacity, OBS"
        );
        assert_eq!(
            crate::error::Error::MicrophoneExclusive(Vec::new()).to_string(),
            "the microphone is held in exclusive mode by another app"
        );
    }

    #[test]
    fn voice_processing_is_tried_again_a_while_after_it_failed() {
        let audio = FlakyVoiceProcessing::default();
        let device = Some("flaky voice processing".to_string());
        let start = Instant::now();
        let open = |now| open_at(&audio, device.clone(), 16_000, 320, true, now).is_ok();

        assert!(!open(start));
        assert!(!open(start + Duration::from_secs(1)));
        assert_eq!(audio.attempts.load(Ordering::SeqCst), 1);
        assert!(open(start + VOICE_PROCESSING_RETRY));
    }
}
