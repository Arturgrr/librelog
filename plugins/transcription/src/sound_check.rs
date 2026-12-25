//! The sound check before a call: the microphone's level while you speak,
//! and a short test tone that the computer's audio capture should hear and
//! the microphone should not.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anlg_audio::voice_filter::{VoiceFilter, VoiceFilterMode};
use anlg_audio::{AudioProvider, CaptureStream, sound_check};
use futures_util::StreamExt;
use tauri::Manager;
use tokio::time::Instant;

const SAMPLE_RATE: u32 = 16_000;
const PLAYBACK_RATE: u32 = 48_000;
const LISTEN: Duration = Duration::from_secs(3);
/// Long enough for you and then someone else to talk.
const LISTEN_OWN_VOICE: Duration = Duration::from_secs(8);
const BETWEEN_PLAYBACKS: Duration = Duration::from_millis(600);
const BEFORE_TONE: Duration = Duration::from_millis(500);
// The tone takes a moment to come back through the capture.
const AFTER_TONE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MicrophoneCheck {
    /// The loudest moment, in dBFS.
    pub loudest_dbfs: f32,
    pub heard: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SystemAudioCheck {
    Heard,
    /// The capture ran but the tone never reached it.
    Silent,
    /// The computer's audio could not be captured at all.
    Unavailable,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SoundOutputCheck {
    pub system_audio: SystemAudioCheck,
    /// The microphone heard the tone from the speakers.
    pub echo: bool,
    pub microphone_available: bool,
}

#[derive(Clone, Copy)]
enum Side {
    Mic,
    Speaker,
}

/// What `stream` delivers until `end`, split at `split`; none when it
/// delivered nothing.
async fn collect(
    mut stream: CaptureStream,
    side: Side,
    split: Instant,
    end: Instant,
) -> Option<(Vec<f32>, Vec<f32>)> {
    let (mut before, mut during, mut delivered) = (Vec::new(), Vec::new(), false);
    while let Ok(Some(Ok(frame))) = tokio::time::timeout_at(end, stream.next()).await {
        delivered = true;
        let samples = match side {
            Side::Mic => frame.raw_mic,
            Side::Speaker => frame.raw_speaker,
        };
        if Instant::now() < split {
            before.extend_from_slice(&samples);
        } else {
            during.extend_from_slice(&samples);
        }
    }
    delivered.then_some((before, during))
}

fn audio<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Arc<dyn AudioProvider> {
    app.state::<Arc<dyn AudioProvider>>().inner().clone()
}

fn tone() -> &'static [u8] {
    static TONE: OnceLock<Vec<u8>> = OnceLock::new();
    TONE.get_or_init(|| sound_check::tone_wav(PLAYBACK_RATE))
}

/// Listens to `device` (the default with none) for a few seconds while you
/// speak.
#[tauri::command]
#[specta::specta]
pub async fn check_microphone<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    device: Option<String>,
) -> Result<MicrophoneCheck, String> {
    let chunk_size = anlg_audio_utils::chunk_size_for_stt(SAMPLE_RATE);
    let stream = audio(&app)
        .open_mic_capture(device, SAMPLE_RATE, chunk_size)
        .map_err(|error| error.to_string())?;
    let end = Instant::now() + LISTEN;
    let (samples, _) = collect(stream, Side::Mic, end, end)
        .await
        .ok_or_else(|| "The microphone delivered no sound.".to_string())?;
    let loudest_dbfs = sound_check::loudest_dbfs(&samples, SAMPLE_RATE);
    Ok(MicrophoneCheck {
        loudest_dbfs,
        heard: loudest_dbfs >= sound_check::MIC_HEARD_DBFS,
    })
}

/// Plays a short tone through the default output while capturing the
/// computer's audio and `device`, to tell whether calls will be recorded and
/// whether the microphone picks up the speakers.
#[tauri::command]
#[specta::specta]
pub async fn check_sound_output<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    device: Option<String>,
) -> Result<SoundOutputCheck, String> {
    let audio = audio(&app);
    let chunk_size = anlg_audio_utils::chunk_size_for_stt(SAMPLE_RATE);
    let mic = audio.open_mic_capture(device, SAMPLE_RATE, chunk_size).ok();
    let speaker = audio.open_speaker_capture(SAMPLE_RATE, chunk_size).ok();
    let split = Instant::now() + BEFORE_TONE;
    let end = split + Duration::from_millis(u64::from(sound_check::TONE_MS)) + AFTER_TONE;
    let listen = |stream: Option<CaptureStream>, side| async move {
        match stream {
            Some(stream) => collect(stream, side, split, end).await,
            None => None,
        }
    };
    let play = async {
        tokio::time::sleep_until(split).await;
        audio.play_bytes(tone())
    };
    let (mic, speaker, playing) =
        tokio::join!(listen(mic, Side::Mic), listen(speaker, Side::Speaker), play);
    drop(playing);

    let heard = |(before, during): &(Vec<f32>, Vec<f32>)| {
        sound_check::heard_tone(
            sound_check::tone_dbfs(before, SAMPLE_RATE),
            sound_check::tone_dbfs(during, SAMPLE_RATE),
        )
    };
    Ok(SoundOutputCheck {
        system_audio: match &speaker {
            None => SystemAudioCheck::Unavailable,
            Some(samples) if heard(samples) => SystemAudioCheck::Heard,
            Some(_) => SystemAudioCheck::Silent,
        },
        echo: mic.as_ref().is_some_and(heard),
        microphone_available: mic.is_some(),
    })
}

/// Records a few seconds from `device` and plays them back through the voice
/// filter in `mode`, so you can hear what a call would hear while you dictate.
#[tauri::command]
#[specta::specta]
pub async fn preview_voice_filter<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    mode: String,
    device: Option<String>,
) -> Result<(), String> {
    let mode =
        VoiceFilterMode::parse(&mode).ok_or_else(|| format!("unknown voice filter: {mode}"))?;
    let audio = audio(&app);
    let chunk_size = anlg_audio_utils::chunk_size_for_stt(SAMPLE_RATE);
    let stream = audio
        .open_mic_capture(device, SAMPLE_RATE, chunk_size)
        .map_err(|error| error.to_string())?;
    let end = Instant::now() + LISTEN;
    let (mut samples, _) = collect(stream, Side::Mic, end, end)
        .await
        .ok_or_else(|| "The microphone delivered no sound.".to_string())?;
    VoiceFilter::new(mode, SAMPLE_RATE).process(&mut samples, true);
    play(audio.as_ref(), samples).await;
    Ok(())
}

async fn play(audio: &dyn AudioProvider, samples: Vec<f32>) {
    let duration = Duration::from_secs_f64(samples.len() as f64 / f64::from(SAMPLE_RATE));
    let playing = audio.play_samples(samples, SAMPLE_RATE);
    tokio::time::sleep(duration).await;
    drop(playing);
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OwnVoicePreview {
    /// Nothing is cut while it is `false`.
    pub recognized: bool,
    pub silenced_seconds: f32,
}

/// Records a few seconds from `device`, then plays them as they were and as
/// "Keep only my voice" leaves them.
#[tauri::command]
#[specta::specta]
pub async fn preview_own_voice<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    human_id: String,
    device: Option<String>,
) -> Result<OwnVoicePreview, String> {
    let gate = if crate::voiceprint::load_owner(&app, &human_id).await {
        anlg_voiceprint::own_voice::gate()
    } else {
        None
    };
    let mut gate = gate.ok_or_else(|| "Your voice is not known yet.".to_string())?;
    let audio = audio(&app);
    let chunk_size = anlg_audio_utils::chunk_size_for_stt(SAMPLE_RATE);
    let stream = audio
        .open_mic_capture(device, SAMPLE_RATE, chunk_size)
        .map_err(|error| error.to_string())?;
    let end = Instant::now() + LISTEN_OWN_VOICE;
    let (samples, _) = collect(stream, Side::Mic, end, end)
        .await
        .ok_or_else(|| "The microphone delivered no sound.".to_string())?;
    let (samples, kept, gate) = tauri::async_runtime::spawn_blocking(move || {
        let mut kept = gate.process(&samples);
        kept.extend(gate.flush());
        (samples, kept, gate)
    })
    .await
    .map_err(|error| error.to_string())?;
    play(audio.as_ref(), samples).await;
    tokio::time::sleep(BETWEEN_PLAYBACKS).await;
    play(audio.as_ref(), kept).await;
    Ok(OwnVoicePreview {
        recognized: gate.owner_heard(),
        silenced_seconds: gate.silenced_seconds(),
    })
}
