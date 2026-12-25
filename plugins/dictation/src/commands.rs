use std::sync::Arc;

use tauri::Manager;

use crate::{
    events::HudEvent,
    ext::DictationPluginExt,
    level::{LevelSource, LevelUpdate},
    microphone::MicrophoneChoice,
    recorder::{Feedback, RecordedAudio, Recorder},
};

/// Fails fast when text could not be inserted where the focus is now. Skipped
/// while an insertion is in flight, which it must not disturb.
#[tauri::command]
#[specta::specta]
pub(crate) async fn check_insertion() -> Result<(), String> {
    crate::insertion::check().await
}

/// The most a dictation or paste-last inserts: hours of speech, well within what a paste or an
/// Accessibility edit takes at once.
const MAX_INSERT_BYTES: usize = 2_000_000;

fn insertable(text: &str) -> Result<(), String> {
    if text.contains('\0') {
        return Err("Dictation text contains an unsupported NUL character".into());
    }
    if text.is_empty() {
        return Err("Dictation text is empty".into());
    }
    if text.len() > MAX_INSERT_BYTES {
        return Err(
            "This dictation is too long to insert. Copy your last dictation from Settings > Dictation."
                .into(),
        );
    }
    Ok(())
}

/// How every insertion from now on puts its text in: the method, the apps where a line break is
/// Shift+Enter, and typing into terminals.
#[tauri::command]
#[specta::specta]
pub(crate) fn set_dictation_insertion(options: crate::insertion::InsertionOptions) {
    crate::insertion::set_options(options);
}

/// Inserts `text` where the focus is when its turn comes: insertions run one
/// at a time, in the order they were asked for.
#[tauri::command]
#[specta::specta]
pub(crate) async fn insert_text(text: String) -> Result<(), String> {
    insertable(&text)?;
    crate::insertion::insert(text).await
}

/// Inserts `text` as [`insert_text`] does, into the app `return_to` names: it comes back to the
/// front first when another app, such as Librelog's dictation picker, took it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn insert_text_into(
    text: String,
    return_to: crate::return_to_app::ReturnTarget,
) -> Result<(), String> {
    insertable(&text)?;
    crate::insertion::insert_into(text, return_to).await
}

/// Inserts a dictation where the focus is when its turn comes, fitted to the text before the
/// caret or over the selection a voice edit read; returns what was typed. `exclusions` keeps
/// the field of an excluded app unread. `send` presses Return once the whole dictation is in,
/// while the field it went into still has focus. `return_to`, from `dictation_return_target`
/// as the dictation started, brings that app back first when another one came to the front,
/// and fails without inserting when it can't. With `copy_without_field` in the insertion options,
/// it types nothing where no text field has focus and says so.
#[tauri::command]
#[specta::specta]
pub(crate) async fn insert_dictation(
    text: String,
    mode: crate::insertion::InsertMode,
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
    send: Option<crate::insertion::SendAfterInsert>,
    return_to: Option<crate::return_to_app::ReturnTarget>,
) -> Result<crate::insertion::DictationInsertion, String> {
    insertable(&text)?;
    crate::insertion::insert_dictation(text, mode, exclusions, send, return_to).await
}

/// Types the words a dictation has said so far into the focused field, in
/// place of what it typed live before (see `insertion::linux::live` and, for
/// editors that hide their text on macOS, `insertion::mac_live`).
/// `tentative` follows `text` and may still change. `false` once it can't
/// type live.
#[tauri::command]
#[specta::specta]
pub(crate) async fn type_dictation_live(token: String, text: String, tentative: String) -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        crate::insertion::type_live(&token, &text, &tentative).await
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (token, text, tentative);
        false
    }
}

/// Ends a dictation's live typing: its finished text replaces what it typed,
/// or `None` removes it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn finish_live_typing(
    token: String,
    text: Option<String>,
) -> crate::insertion::LiveTypingEnd {
    #[cfg(target_os = "linux")]
    {
        if crate::insertion::finish_live_typing(&token, text.as_deref()).await {
            crate::insertion::LiveTypingEnd {
                placed: true,
                rest: None,
            }
        } else {
            crate::insertion::LiveTypingEnd::untouched(text)
        }
    }
    #[cfg(target_os = "macos")]
    {
        crate::insertion::finish_live_typing(&token, text).await
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = token;
        crate::insertion::LiveTypingEnd::untouched(text)
    }
}

/// The app in front now, read as a dictation starts and as its recording ends, so its
/// insertion returns to the app it started in only when another came forward meanwhile;
/// `None` when it can't be told.
#[tauri::command]
#[specta::specta]
pub(crate) async fn dictation_return_target() -> Option<crate::return_to_app::ReturnTarget> {
    crate::return_to_app::front().await
}

/// The focused field as a dictation starts: its text around the caret, the selection a voice
/// edit may rewrite, and the window's context for cleanup, each only where the privacy decision
/// and `request` allow.
#[tauri::command]
#[specta::specta]
pub(crate) async fn read_dictation_field(
    request: crate::insertion::field::FieldRequest,
) -> crate::insertion::field::DictationField {
    crate::insertion::read_field(request).await
}

/// The app or website in front and its window, to remember where something was captured or sent;
/// `None` for one the exclusions keep out of context, and while they can't be read.
#[tauri::command]
#[specta::specta]
pub(crate) async fn place_in_front(
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
) -> Option<crate::front_place::FrontPlace> {
    crate::front_place::read(exclusions).await
}

/// Pastes texts one after the other into a window `place_in_front` told of, brought back to the
/// front; fails without pasting when it is gone or can't come back.
#[tauri::command]
#[specta::specta]
pub(crate) async fn paste_into_place(
    texts: Vec<String>,
    place: crate::front_place::FrontPlace,
) -> Result<(), String> {
    for text in &texts {
        insertable(text)?;
    }
    crate::front_place::paste(texts, place).await
}

/// Whether the text of a window's picture can be read here.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ScreenTextSupport {
    Ready,
    /// macOS' Screen Recording permission is missing.
    NeedsPermission,
    /// Nothing here reads text from pictures; the message says what to install.
    Unavailable {
        message: String,
    },
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn screen_text_support() -> ScreenTextSupport {
    tauri::async_runtime::spawn_blocking(|| match anlg_screen_ocr::available() {
        Err(error) => ScreenTextSupport::Unavailable {
            message: error.to_string(),
        },
        Ok(()) if !anlg_screen_ocr::window::allowed() => ScreenTextSupport::NeedsPermission,
        Ok(()) => ScreenTextSupport::Ready,
    })
    .await
    .unwrap_or(ScreenTextSupport::Unavailable {
        message: String::new(),
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn hud<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    event: HudEvent,
) -> Result<(), String> {
    app.dictation().hud(event).await.map_err(|e| e.to_string())
}

/// Records for in-app dictation, from the same microphone as system-wide
/// dictation: without a chosen one, a Bluetooth default gives way to a wired
/// one unless `avoid_bluetooth_microphone` is false. `updates` hears when the
/// microphone fails before the recording is stopped.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_recording<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    microphone_device: Option<String>,
    owner: String,
    avoid_bluetooth_microphone: Option<bool>,
    updates: tauri::ipc::Channel<crate::preview::RecordingUpdate>,
) -> Result<(), String> {
    let audio = app
        .state::<Arc<dyn anlg_audio::AudioProvider>>()
        .inner()
        .clone();
    let microphone_device =
        choose_microphone(&audio, microphone_device, avoid_bluetooth_microphone)
            .await?
            .device;
    app.state::<Recorder>()
        .start_with_feedback(
            audio,
            microphone_device,
            owner,
            Feedback {
                updates: Some(updates),
                ..Feedback::default()
            },
        )
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_recording<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    owner: String,
) -> Result<RecordedAudio, String> {
    app.state::<Recorder>()
        .stop(&owner)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn cancel_recording<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    owner: String,
) -> Result<(), String> {
    app.state::<Recorder>()
        .cancel(&owner)
        .await
        .map_err(|error| error.to_string())
}

/// Cancels the recording as `cancel_recording` does but keeps what it recorded, for the
/// dictation history; `None` when nothing was recorded. Discarded like a stopped recording.
#[tauri::command]
#[specta::specta]
pub(crate) async fn cancel_recording_keeping_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    owner: String,
) -> Result<Option<RecordedAudio>, String> {
    app.state::<Recorder>()
        .cancel_keeping(&owner, true)
        .await
        .map_err(|error| error.to_string())
}

/// A copy of a stopped dictation with its long pauses cut, for a batch
/// transcription to send instead; `None` when it has none. Discarded like a
/// recording.
#[tauri::command]
#[specta::specta]
pub(crate) async fn skip_long_pauses<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    file_path: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Recorder>().skip_long_pauses(&file_path)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn discard_recording<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    file_path: String,
) -> Result<(), String> {
    app.state::<Recorder>()
        .discard(file_path)
        .map_err(|error| error.to_string())
}

/// Keeps the dictation microphone open between dictations, so each one
/// includes a moment from before its shortcut, or closes it. A change waits
/// for a dictation reading the open microphone to end. Without a chosen
/// microphone it follows the system default, and a Bluetooth default gives
/// way to a wired one unless `avoid_bluetooth_microphone` is false.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_warm_microphone<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    enabled: bool,
    microphone_device: Option<String>,
    avoid_bluetooth_microphone: Option<bool>,
) -> Result<(), String> {
    let audio = app
        .state::<Arc<dyn anlg_audio::AudioProvider>>()
        .inner()
        .clone();
    let avoid = avoid_bluetooth_microphone.unwrap_or(true);
    let recorder = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        recorder
            .state::<Recorder>()
            .set_warm_microphone(audio, microphone_device, avoid, enabled)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

/// Keeps the microphone open for `keep_open_seconds` after each dictation (0
/// closes it as the dictation ends), so a quick next one starts at once, and
/// records dictations through the system's voice processing (Voice Isolation
/// on macOS) with `voice_isolation`, falling back to the microphone as it is.
/// `noise_reduction` cuts background noise from dictations as they record, and
/// `own_voice_only` other people's voices once the transcription plugin loaded
/// the voice to keep.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_microphone_options<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    keep_open_seconds: u32,
    voice_isolation: bool,
    noise_reduction: bool,
    own_voice_only: bool,
) -> Result<(), String> {
    let recorder = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        recorder.state::<Recorder>().set_microphone_options(
            Some(std::time::Duration::from_secs(keep_open_seconds.into())),
            voice_isolation,
            noise_reduction,
            own_voice_only,
        )
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

/// Which input each multi-channel microphone records, by device name,
/// counted from 1; a device left out records the mix of all of them. A
/// microphone kept open reopens on its new input.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_input_channels<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    channels: std::collections::HashMap<String, u16>,
) -> Result<(), String> {
    app.state::<Arc<dyn anlg_audio::AudioProvider>>()
        .set_input_channels(channels);
    let recorder = app.clone();
    tauri::async_runtime::spawn_blocking(move || recorder.state::<Recorder>().reopen_microphone())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

/// The microphone `microphone_device` opens as and how many input channels
/// it has, so Settings offers a choice of input only on an audio interface.
#[tauri::command]
#[specta::specta]
pub(crate) async fn microphone_channels<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    microphone_device: Option<String>,
) -> Result<MicrophoneChannels, String> {
    let audio = app
        .state::<Arc<dyn anlg_audio::AudioProvider>>()
        .inner()
        .clone();
    let (device, channels) =
        tauri::async_runtime::spawn_blocking(move || audio.mic_channels(microphone_device))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
    Ok(MicrophoneChannels { device, channels })
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MicrophoneChannels {
    pub device: String,
    pub channels: u16,
}

/// How long coreaudiod takes to come back once launchd starts it again,
/// before the microphone kept open reopens.
const CORE_AUDIO_RESTART: std::time::Duration = std::time::Duration::from_secs(2);

/// Restarts macOS's audio service after asking for an administrator's
/// password, for a microphone that will not open or switch; then reopens the
/// microphone kept open. Fails elsewhere.
#[tauri::command]
#[specta::specta]
pub(crate) async fn restart_core_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<crate::audio_reset::AudioReset, String> {
    let reset = tauri::async_runtime::spawn_blocking(crate::audio_reset::restart_core_audio)
        .await
        .map_err(|error| error.to_string())??;
    if reset == crate::audio_reset::AudioReset::Restarted {
        tokio::time::sleep(CORE_AUDIO_RESTART).await;
        let recorder = app.clone();
        let reopened = tauri::async_runtime::spawn_blocking(move || {
            recorder.state::<Recorder>().reopen_microphone()
        })
        .await
        .map_err(|error| error.to_string())?;
        if let Err(error) = reopened {
            tracing::warn!(%error, "the microphone did not reopen after restarting audio");
        }
    }
    Ok(reset)
}

/// The app holding macOS's Secure Keyboard Entry, which keeps dictation
/// from typing into it; none while it is off, its owner is unknown, or elsewhere.
#[tauri::command]
#[specta::specta]
pub(crate) async fn secure_input_holder() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(anlg_dictation_ui_macos::secure_input_holder)
            .await
            .ok()
            .flatten()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Tunes the speech detector that decides whether a dictation holds speech:
/// `threshold` (0.1-0.9) is how sure it must be, lower hearing quieter speech;
/// `min_silence_ms` is how long a silence ends speech.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_vad_tuning(threshold: f32, min_silence_ms: u32) {
    crate::speech::set_vad_tuning(threshold, min_silence_ms);
}

/// Mutes the dictation that records, or unmutes it: muted, what the
/// microphone hears is left out of the recording, which goes on.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_dictation_muted<R: tauri::Runtime>(app: tauri::AppHandle<R>, muted: bool) {
    app.state::<Recorder>().set_muted(muted);
}

/// Which of `candidates` (BCP-47 codes, the languages the person speaks) a
/// dictation's `text` is in, as given; none for text too short to tell or
/// fewer than two candidates.
#[tauri::command]
#[specta::specta]
pub(crate) async fn detect_dictation_language(
    text: String,
    candidates: Vec<String>,
) -> Option<String> {
    crate::language::dictation_language(&text, &candidates)
}

/// When the start cue began and stopped playing, in milliseconds since the
/// Unix epoch.
#[derive(Debug, Clone, Copy, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CueSpan {
    pub start_ms: f64,
    pub end_ms: f64,
}

/// When a dictation's shortcut went down and when its start cue played.
#[derive(Debug, Clone, Copy, Default, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingTiming {
    pub pressed_at_ms: Option<f64>,
    pub start_cue: Option<CueSpan>,
}

fn epoch_ms(ms: f64) -> Option<std::time::SystemTime> {
    (ms.is_finite() && ms >= 0.0)
        .then(|| std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(ms / 1_000.0))
}

/// Listens for one turn of a voice conversation: `updates` hears
/// `speechStarted` when someone talks, from when it records, and `silence`
/// once they have been quiet for `silence_ms`. With `without_echo` what the
/// computer plays is taken out, so an answer read aloud can be talked over.
/// A dictation takes the microphone from it (`yielded`).
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_voice_turn<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    microphone_device: Option<String>,
    owner: String,
    avoid_bluetooth_microphone: Option<bool>,
    without_echo: bool,
    silence_ms: u32,
    updates: tauri::ipc::Channel<crate::preview::RecordingUpdate>,
) -> Result<(), String> {
    let audio = app
        .state::<Arc<dyn anlg_audio::AudioProvider>>()
        .inner()
        .clone();
    let microphone_device =
        choose_microphone(&audio, microphone_device, avoid_bluetooth_microphone)
            .await?
            .device;
    app.state::<Recorder>()
        .start_with_feedback(
            audio,
            microphone_device,
            owner,
            Feedback {
                updates: Some(updates),
                silence_stop: Some(std::time::Duration::from_millis(silence_ms.into())),
                voice_turn: Some(crate::voice_turn::VoiceTurn { without_echo }),
                ..Feedback::default()
            },
        )
        .map_err(|error| error.to_string())
}

/// Records for system-wide dictation: the HUD follows the microphone, the
/// live preview's words arrive over `updates`, and `environment` quiets other
/// audio and keeps the computer awake until the recording ends. `timing.pressed_at_ms`
/// is when the shortcut went down, in milliseconds since the Unix epoch, and
/// `timing.start_cue` when the start cue played, which the open microphone silences
/// unless someone talks over it.
/// Without a chosen microphone, a Bluetooth default gives way to a wired one
/// unless `avoid_bluetooth_microphone` is false.
// The webview passes each argument by name.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_system_recording<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    microphone_device: Option<String>,
    owner: String,
    preview: Option<crate::preview::PreviewConfig>,
    updates: tauri::ipc::Channel<crate::preview::RecordingUpdate>,
    environment: Option<crate::environment::RecordingEnvironment>,
    timing: Option<RecordingTiming>,
    avoid_bluetooth_microphone: Option<bool>,
    pieces: Option<crate::pieces::PiecesConfig>,
    silence_stop_ms: Option<u32>,
) -> Result<(), String> {
    let audio = app
        .state::<Arc<dyn anlg_audio::AudioProvider>>()
        .inner()
        .clone();
    let microphone_device =
        choose_microphone(&audio, microphone_device, avoid_bluetooth_microphone)
            .await?
            .device;
    let hud = app.clone();
    let meter: crate::recorder::Meter = Arc::new(move |rms| hud.dictation().meter(rms));
    let timing = timing.unwrap_or_default();
    app.state::<Recorder>()
        .start_with_feedback(
            audio,
            microphone_device,
            owner,
            Feedback {
                preview,
                pieces,
                updates: Some(updates),
                meter: Some(meter),
                environment,
                pressed_at: timing.pressed_at_ms.and_then(epoch_ms),
                start_cue: timing
                    .start_cue
                    .and_then(|cue| epoch_ms(cue.start_ms).zip(epoch_ms(cue.end_ms))),
                silence_stop: silence_stop_ms
                    .filter(|ms| *ms > 0)
                    .map(|ms| std::time::Duration::from_millis(ms.into())),
                voice_turn: None,
            },
        )
        .map_err(|error| error.to_string())
}

/// The microphone a dictation records from given the chosen one, and the
/// Bluetooth default it passes over. `avoid_bluetooth_microphone` is on
/// unless a build says otherwise.
async fn choose_microphone(
    audio: &Arc<dyn anlg_audio::AudioProvider>,
    microphone_device: Option<String>,
    avoid_bluetooth_microphone: Option<bool>,
) -> Result<MicrophoneChoice, String> {
    let audio = audio.clone();
    let avoid = avoid_bluetooth_microphone.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        crate::microphone::choose(audio.as_ref(), microphone_device, avoid)
    })
    .await
    .map_err(|error| error.to_string())
}

/// Which microphone dictation records from with these settings, for the
/// note in Settings.
#[tauri::command]
#[specta::specta]
pub(crate) async fn dictation_microphone<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    microphone_device: Option<String>,
    avoid_bluetooth_microphone: bool,
) -> Result<MicrophoneChoice, String> {
    let audio = app
        .state::<Arc<dyn anlg_audio::AudioProvider>>()
        .inner()
        .clone();
    choose_microphone(&audio, microphone_device, Some(avoid_bluetooth_microphone)).await
}

/// Sends the level of the microphone dictation would record from over
/// `levels` until `stop_input_level`, a minute, or a dictation that needs the
/// microphone; never records. Callers check microphone access first, so this
/// never prompts for it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_input_level<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    microphone_device: Option<String>,
    avoid_bluetooth_microphone: bool,
    levels: tauri::ipc::Channel<LevelUpdate>,
) -> Result<LevelSource, String> {
    let audio = app
        .state::<Arc<dyn anlg_audio::AudioProvider>>()
        .inner()
        .clone();
    let microphone_device =
        choose_microphone(&audio, microphone_device, Some(avoid_bluetooth_microphone))
            .await?
            .device;
    // Opening a microphone blocks.
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Recorder>().monitor_level(
            audio.as_ref(),
            microphone_device,
            move |update| levels.send(update).is_ok(),
            crate::level::MAX_LEVEL_MONITOR,
        )
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_input_level<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.state::<Recorder>().stop_level();
}

/// Listens to the open microphone ([`set_warm_microphone`]) for the wake word's phrases with the
/// downloaded `model`, until stopped or started again.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_wake_word<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: String,
    phrases: anlg_dictation_core::WakePhrases,
    updates: tauri::ipc::Channel<crate::wake::WakeUpdate>,
) {
    app.state::<crate::wake::Wake>()
        .start(app.clone(), model, phrases, move |update| {
            updates.send(update).is_ok()
        });
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_wake_word<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.state::<crate::wake::Wake>().stop();
}

/// Suggests how the text being typed goes on, in any app, until stopped or started again.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_autocomplete<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    options: crate::autocomplete::AutocompleteOptions,
    updates: tauri::ipc::Channel<crate::autocomplete::AutocompleteUpdate>,
) -> Result<(), String> {
    app.state::<crate::autocomplete::Completer>()
        .start(app.clone(), options, move |update| {
            updates.send(update).is_ok()
        })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_autocomplete<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.state::<crate::autocomplete::Completer>().stop(&app);
}

/// Types the suggestion shown; false when none is, or the field changed since.
#[tauri::command]
#[specta::specta]
pub(crate) async fn accept_autocomplete<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    exclusions: anlg_dictation_core::context::ContextExclusions,
) -> Result<bool, String> {
    app.state::<crate::autocomplete::Completer>()
        .accept(&app, &exclusions)
        .await
}

/// Whether the screen is locked; false where the system doesn't say.
#[tauri::command]
#[specta::specta]
pub(crate) async fn screen_locked() -> bool {
    crate::screen_lock::locked().await
}

/// Asks macOS to let "Pause media" control each known media player that is
/// running, prompting for any it has not asked about yet, and says where each
/// stands. Empty on other platforms.
#[tauri::command]
#[specta::specta]
pub(crate) async fn request_media_control()
-> Result<Vec<anlg_recording_environment::PlayerControl>, String> {
    // Each prompt blocks until it is answered.
    tauri::async_runtime::spawn_blocking(anlg_recording_environment::request_media_control)
        .await
        .map_err(|error| error.to_string())
}

/// The application in front right now, for the dictation history.
#[tauri::command]
#[specta::specta]
pub(crate) async fn frontmost_app() -> Result<Option<crate::target_app::TargetApp>, String> {
    Ok(crate::target_app::frontmost().await)
}

/// The id of the dictation mode the app or website in focus selects, or `None` for the Global
/// settings. A browser's page is read only for a mode that lists websites, never in a private
/// window, and its address never leaves the plugin.
#[tauri::command]
#[specta::specta]
pub(crate) async fn read_dictation_mode(
    rules: Vec<anlg_dictation_core::modes::ModeRule>,
) -> Option<String> {
    crate::modes::read_mode(rules).await
}

/// The apps with windows open now, for choosing the apps a dictation mode applies to.
#[tauri::command]
#[specta::specta]
pub(crate) async fn running_apps() -> Vec<crate::target_app::TargetApp> {
    crate::target_app::running().await
}

/// Moves a finished recording into the dictation history and returns its
/// file name there; the temporary recording is gone afterwards.
#[tauri::command]
#[specta::specta]
pub(crate) async fn keep_history_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    file_path: String,
) -> Result<String, String> {
    let directory = crate::history::directory(&app).map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::history::keep(&directory, &id, file_path, |path| {
            app.state::<Recorder>().discard(path)
        })
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn history_audio_path<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    file_name: String,
) -> Result<String, String> {
    let directory = crate::history::directory(&app).map_err(|error| error.to_string())?;
    crate::history::resolve(&directory, &file_name)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| error.to_string())
}

/// Puts the kept recording `file_name` on the clipboard as a file, for pasting
/// into a chat, a mail or a file manager.
#[tauri::command]
#[specta::specta]
pub(crate) async fn copy_history_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    file_name: String,
) -> Result<(), String> {
    let directory = crate::history::directory(&app).map_err(|error| error.to_string())?;
    let path =
        crate::history::resolve(&directory, &file_name).map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || copy_file(&path))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(target_os = "linux")]
fn copy_file(path: &std::path::Path) -> Result<(), String> {
    crate::insertion::copy_file(path)
}

#[cfg(not(target_os = "linux"))]
fn copy_file(path: &std::path::Path) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set().file_list(&[path]))
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_history_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    file_names: Vec<String>,
) -> Result<(), String> {
    let directory = crate::history::directory(&app).map_err(|error| error.to_string())?;
    crate::history::delete(&directory, &file_names).map_err(|error| error.to_string())
}

/// Deletes kept audio that no history entry refers to.
#[tauri::command]
#[specta::specta]
pub(crate) async fn prune_history_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    referenced: Vec<String>,
) -> Result<(), String> {
    let directory = crate::history::directory(&app).map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || crate::history::prune(&directory, &referenced))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

/// `text` with each spoken phrase the person saved swapped for what is typed in its place.
#[tauri::command]
#[specta::specta]
pub(crate) async fn apply_dictation_replacements(
    text: String,
    replacements: Vec<anlg_dictation_core::Replacement>,
) -> String {
    anlg_dictation_core::apply_replacements(&text, &replacements)
}

/// `text` spaced and cased to be typed after `before`, the field's text before the caret, or
/// as given when `before` is `None` because the field could not be read.
#[tauri::command]
#[specta::specta]
pub(crate) async fn fit_dictation_text(
    text: String,
    before: Option<String>,
    can_join: bool,
) -> anlg_dictation_core::CaretFit {
    anlg_dictation_core::fit_to_caret(&text, before.as_deref(), can_join)
}

/// `next`, a newly transcribed phrase, appended to `committed`, the dictation's text so far.
#[tauri::command]
#[specta::specta]
pub(crate) async fn join_dictation_transcript(committed: String, next: String) -> String {
    anlg_dictation_core::join_transcript(&committed, &next)
}

/// A dictation's transcript without the subtitle credits models invent at its end and, unless
/// the speech detector heard someone (`speech`), without a lone thanks.
#[tauri::command]
#[specta::specta]
pub(crate) async fn drop_dictation_ghost_text(
    text: String,
    speech: crate::speech::Speech,
) -> String {
    anlg_dictation_core::credits::drop_ghost_text(&text, speech == crate::speech::Speech::Detected)
}

/// `text` without the stop phrase that ended its dictation: a raw dictation, which skips
/// refinement, still never types it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn strip_dictation_stop_phrase(
    text: String,
    phrase: anlg_dictation_core::StopPhrase,
) -> String {
    phrase.strip(text.trim())
}

/// Keeps a dictation's delayed Return, as a spoken send phrase asks for, from being pressed
/// while it still waits.
#[tauri::command]
#[specta::specta]
pub(crate) async fn cancel_dictation_send() {
    crate::insertion::cancel_send();
}

/// `text` without the send phrase that ends it; `None` when it doesn't end with one.
#[tauri::command]
#[specta::specta]
pub(crate) async fn strip_dictation_send_phrase(
    text: String,
    phrase: anlg_dictation_core::SendPhrase,
) -> Option<String> {
    phrase.strip(&text)
}

/// Whether the dictation needs a model call (cleanup or voice edit) and what it says. A `done`
/// plan already holds what to type.
#[tauri::command]
#[specta::specta]
pub(crate) async fn prepare_dictation_refinement(
    mut request: anlg_dictation_core::RefineRequest,
) -> anlg_dictation_core::RefinePlan {
    // Without a model, the words are typed as they were said.
    if anlg_managed_policy::disables(anlg_managed_policy::Feature::AiRewriting) {
        request.model_ready = false;
    }
    anlg_dictation_core::prepare_refinement(request)
}

/// Whether finishing a dictation's `text` with `rules` reads the clipboard: only when it says
/// the clipboard phrase, so the clipboard is otherwise never read.
#[tauri::command]
#[specta::specta]
pub(crate) async fn dictation_output_wants_clipboard(
    text: String,
    rules: anlg_dictation_core::OutputRules,
) -> bool {
    rules.wants_clipboard(&text)
}

/// A dictation's `text` with its clipboard phrase replaced by `clipboard` and its signature
/// appended, as the person turned each on. Never used for a voice edit.
#[tauri::command]
#[specta::specta]
pub(crate) async fn finish_dictation_output(
    text: String,
    rules: anlg_dictation_core::OutputRules,
    clipboard: Option<String>,
) -> String {
    rules.finish(&text, clipboard.as_deref())
}

/// What a dictation script can reach, and why it doesn't load if it doesn't. Runs its top level
/// without the network.
#[tauri::command]
#[specta::specta]
pub(crate) async fn check_dictation_script(
    source: String,
) -> Result<crate::scripts::ScriptCheck, String> {
    tauri::async_runtime::spawn_blocking(move || crate::scripts::check(&source))
        .await
        .map_err(|error| error.to_string())
}

/// `text` through the person's `scripts` in order, each in its own engine with a time and memory
/// limit. A script that fails leaves the text as it was.
#[tauri::command]
#[specta::specta]
pub(crate) async fn run_dictation_scripts(
    text: String,
    scripts: Vec<crate::scripts::DictationScript>,
    context: anlg_script_transform::ScriptContext,
) -> Result<crate::scripts::ScriptsOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || crate::scripts::run(text, &scripts, &context))
        .await
        .map_err(|error| error.to_string())
}

/// What to type once the model call from `prepare_dictation_refinement` settled.
#[tauri::command]
#[specta::specta]
pub(crate) async fn resolve_dictation_refinement(
    pending: anlg_dictation_core::PendingRefinement,
    reply: anlg_dictation_core::ModelReply,
) -> anlg_dictation_core::RefineOutcome {
    anlg_dictation_core::resolve_refinement(pending, reply)
}

/// Whether a dictation may read this window's title and text for context. `exclusions` is
/// `None` while the person's exclusions can't be read, which denies.
#[tauri::command]
#[specta::specta]
pub(crate) async fn decide_dictation_context(
    enabled: bool,
    facts: anlg_dictation_core::context::WindowFacts,
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
) -> anlg_dictation_core::context::ContextAccess {
    anlg_dictation_core::context::decide_context(enabled, &facts, exclusions.as_ref())
}

/// Whether the text around the caret may be read, on this device only, to fit a dictation.
#[tauri::command]
#[specta::specta]
pub(crate) async fn may_read_dictation_for_fitting(
    facts: anlg_dictation_core::context::WindowFacts,
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
) -> bool {
    anlg_dictation_core::context::may_read_for_fitting(&facts, exclusions.as_ref())
}

/// The distinctive terms of `text` (names, products, handles), most frequent first. `heading`
/// reads every word as mid-sentence, for a title or an app name.
#[tauri::command]
#[specta::specta]
pub(crate) async fn extract_dictation_terms(
    text: String,
    heading: bool,
    limit: Option<u32>,
) -> Vec<String> {
    let limit = limit.map_or(anlg_dictation_core::context::MAX_CONTEXT_TERMS, |limit| {
        (limit as usize).min(anlg_dictation_core::terms::MAX_TERMS)
    });
    anlg_dictation_core::terms::distinctive_terms(
        &text,
        crate::insertion::field::ordinary_words(),
        heading,
        limit,
    )
}

/// The terms speech-to-text hears for one dictation, highest first.
#[tauri::command]
#[specta::specta]
pub(crate) async fn rank_dictation_terms(request: anlg_dictation_core::RankRequest) -> Vec<String> {
    anlg_dictation_core::rank_terms(&request)
}

/// The weights blob after `request.event`, for the caller to store in place of the old one.
#[tauri::command]
#[specta::specta]
pub(crate) async fn record_dictation_terms(request: anlg_dictation_core::RecordRequest) -> String {
    anlg_dictation_core::record_terms(request)
}

/// Dictionary terms worth suggesting from how the person corrected what a dictation typed.
#[tauri::command]
#[specta::specta]
pub(crate) async fn suggest_dictation_terms(
    request: anlg_dictation_core::SuggestRequest,
) -> Vec<String> {
    anlg_dictation_core::suggest_terms(&request)
}

/// What the person kept of a dictation, from the field around the caret when it started and
/// now; `None` when the field was sent, cleared, or rewritten around it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn kept_dictation_text(
    start: anlg_dictation_core::corrections::FieldText,
    now: anlg_dictation_core::corrections::FieldText,
) -> Option<String> {
    anlg_dictation_core::corrections::kept_text(&start, &now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_dictation_inserts_and_only_an_empty_or_huge_one_is_refused() {
        assert!(insertable(&"palavra ".repeat(50_000)).is_ok());
        assert_eq!(insertable(""), Err("Dictation text is empty".into()));
        assert!(
            insertable(&"a".repeat(MAX_INSERT_BYTES + 1))
                .unwrap_err()
                .contains("too long to insert")
        );
        assert!(insertable("a\0b").is_err());
    }
}

/// Takes `inserted`, the last dictation typed, back out of the focused field, only while it
/// still sits right before the caret with nothing selected.
#[tauri::command]
#[specta::specta]
pub(crate) async fn undo_dictation(
    inserted: String,
    exclusions: Option<anlg_dictation_core::context::ContextExclusions>,
) -> Result<(), String> {
    crate::insertion::undo(inserted, exclusions).await
}

/// `habits` with what correcting `inserted` into `kept` taught about the person's punctuation,
/// or `None` when it taught nothing.
#[tauri::command]
#[specta::specta]
pub(crate) async fn learn_dictation_punctuation(
    inserted: String,
    kept: String,
    habits: Option<String>,
) -> Option<String> {
    anlg_dictation_core::punctuation::learn_punctuation(&inserted, &kept, habits.as_deref())
}

/// The command `text` says after the command `word`, if it is one.
#[tauri::command]
#[specta::specta]
pub(crate) async fn parse_voice_command(
    text: String,
    word: Option<String>,
) -> Option<anlg_dictation_core::voice_command::VoiceCommand> {
    anlg_dictation_core::voice_command::parse_voice_command(&text, word.as_deref())
}

/// Runs a spoken command the person confirmed.
#[tauri::command]
#[specta::specta]
pub(crate) async fn run_voice_command(
    command: anlg_dictation_core::voice_command::VoiceCommand,
) -> Result<(), String> {
    crate::voice_command::run(command).await
}

/// The microphone dictation records from while a laptop's lid is closed; `None` for the usual.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_clamshell_microphone(device: Option<String>) {
    crate::lid::set_clamshell_microphone(device);
}

/// The kept recordings among `newest_first` past `max_bytes` in all, oldest last.
#[tauri::command]
#[specta::specta]
pub(crate) async fn history_audio_over_limit<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    newest_first: Vec<String>,
    max_bytes: u64,
) -> Result<Vec<String>, String> {
    let directory = crate::history::directory(&app).map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::history::over_limit(&directory, &newest_first, max_bytes)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

/// Saves every kept recording in a ZIP at `destination`; returns how many.
#[tauri::command]
#[specta::specta]
pub(crate) async fn export_history_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    destination: String,
) -> Result<u32, String> {
    let directory = crate::history::directory(&app).map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::history::export_zip(&directory, std::path::Path::new(&destination))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}
