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

/// The microphone for `explicit`, the one the person chose if any.
pub(crate) fn choose(
    audio: &dyn anlg_audio::AudioProvider,
    explicit: Option<String>,
    avoid_bluetooth: bool,
) -> MicrophoneChoice {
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
