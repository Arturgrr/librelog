//! Which microphone a dictation opens: a Bluetooth default gives way to the
//! built-in or wired microphone unless one was chosen
//! ([`anlg_audio_device::choose_input`]).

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

/// Microphones that refused voice processing since it was last turned on,
/// which open the normal way without trying it again.
static WITHOUT_VOICE_PROCESSING: std::sync::Mutex<Vec<Option<String>>> =
    std::sync::Mutex::new(Vec::new());

/// Voice processing was turned on or off: every microphone may try it again.
pub(crate) fn forget_voice_processing_failures() {
    WITHOUT_VOICE_PROCESSING
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clear();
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
    let refused = || {
        WITHOUT_VOICE_PROCESSING
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    };
    if voice_isolation && !refused().contains(&device) {
        match audio.open_voice_processing_mic_capture(device.clone(), sample_rate, chunk_size) {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                tracing::warn!(%error, "voice processing failed; using the microphone as it is");
                refused().push(device.clone());
            }
        }
    }
    audio.open_mic_capture(device, sample_rate, chunk_size)
}
