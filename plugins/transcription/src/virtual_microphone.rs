//! The filtered "Librelog Microphone" for call apps: keeps it served while
//! it is on, and the real microphone open only while an app reads it.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anlg_audio::AudioProvider;
use anlg_audio::voice_filter::VoiceFilterMode;
use anlg_virtual_mic::{DriverState, SAMPLE_RATE, VirtualMic};
use futures_util::StreamExt;
use tauri::Manager;

/// 10 ms.
const CHUNK: usize = SAMPLE_RATE as usize / 100;
const LOOK: Duration = Duration::from_millis(100);
const RETRY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VirtualMicrophoneConfig {
    pub enabled: bool,
    pub mode: String,
    /// The real microphone, or the default one.
    pub device: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum VirtualMicrophoneDriver {
    NotNeeded,
    Unavailable,
    NotInstalled,
    Installed,
    Outdated,
}

impl From<DriverState> for VirtualMicrophoneDriver {
    fn from(state: DriverState) -> Self {
        match state {
            DriverState::NotNeeded => Self::NotNeeded,
            DriverState::Unavailable => Self::Unavailable,
            DriverState::NotInstalled => Self::NotInstalled,
            DriverState::Installed => Self::Installed,
            DriverState::Outdated => Self::Outdated,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VirtualMicrophoneStatus {
    /// False on Windows, which has no way to add one without a kernel driver.
    pub supported: bool,
    pub driver: VirtualMicrophoneDriver,
    /// A call app is using it now.
    pub in_use: bool,
    pub problem: Option<String>,
}

#[derive(Default)]
pub(crate) struct VirtualMicrophone {
    service: Arc<VirtualMic>,
    current: tokio::sync::Mutex<Option<VirtualMicrophoneConfig>>,
    pump: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    microphone_problem: Arc<Mutex<Option<String>>>,
    /// One administrator prompt at a time.
    changing_driver: tokio::sync::Mutex<()>,
}

fn set(problem: &Mutex<Option<String>>, value: Option<String>) {
    *problem.lock().unwrap_or_else(PoisonError::into_inner) = value;
}

impl VirtualMicrophone {
    async fn configure(&self, audio: Arc<dyn AudioProvider>, config: VirtualMicrophoneConfig) {
        let mut current = self.current.lock().await;
        if current.as_ref() == Some(&config) {
            return;
        }
        if let Some(mode) = VoiceFilterMode::parse(&config.mode) {
            self.service.set_mode(mode);
        }
        let running = current
            .as_ref()
            .filter(|previous| previous.enabled)
            .map(|previous| &previous.device);
        let wanted = config.enabled.then_some(&config.device);
        if running != wanted {
            let pump = wanted.map(|device| {
                tauri::async_runtime::spawn(pump(
                    self.service.clone(),
                    audio,
                    device.clone(),
                    self.microphone_problem.clone(),
                ))
            });
            let previous = std::mem::replace(
                &mut *self.pump.lock().unwrap_or_else(PoisonError::into_inner),
                pump,
            );
            if let Some(previous) = previous {
                previous.abort();
            }
            set(&self.microphone_problem, None);
        }
        let (service, enabled) = (self.service.clone(), config.enabled);
        // Turning it off waits for the system to let go of it.
        let _ = tauri::async_runtime::spawn_blocking(move || service.set_enabled(enabled)).await;
        *current = Some(config);
    }
}

/// Passes the real microphone on while an app reads the virtual one.
async fn pump(
    service: Arc<VirtualMic>,
    audio: Arc<dyn AudioProvider>,
    device: Option<String>,
    problem: Arc<Mutex<Option<String>>>,
) {
    loop {
        if !service.wants_audio() {
            tokio::time::sleep(LOOK).await;
            continue;
        }
        let failed = match audio.open_mic_capture(device.clone(), SAMPLE_RATE, CHUNK) {
            Err(error) => Some(error.to_string()),
            Ok(mut stream) => loop {
                if !service.wants_audio() {
                    break None;
                }
                match tokio::time::timeout(LOOK, stream.next()).await {
                    Err(_) => {}
                    Ok(Some(Ok(frame))) => service.push(&frame.raw_mic),
                    Ok(Some(Err(error))) => break Some(error.to_string()),
                    Ok(None) => break Some("The microphone stopped.".to_owned()),
                }
            },
        };
        let retry = failed.is_some();
        if let Some(error) = &failed {
            tracing::warn!(%error, "virtual_microphone_input_failed");
        }
        set(&problem, failed);
        if retry {
            tokio::time::sleep(RETRY).await;
        }
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_virtual_microphone<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    config: VirtualMicrophoneConfig,
) -> Result<(), String> {
    let audio = app.state::<Arc<dyn AudioProvider>>().inner().clone();
    app.state::<VirtualMicrophone>()
        .configure(audio, config)
        .await;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn virtual_microphone_status<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<VirtualMicrophoneStatus, String> {
    let state = app.state::<VirtualMicrophone>();
    let problem = state
        .microphone_problem
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .or_else(|| state.service.problem());
    Ok(VirtualMicrophoneStatus {
        supported: anlg_virtual_mic::SUPPORTED,
        driver: anlg_virtual_mic::driver_state().into(),
        in_use: state.service.wants_audio(),
        problem,
    })
}

/// While you dictate, call apps hear the filter instead of your voice.
#[tauri::command]
#[specta::specta]
pub(crate) fn set_virtual_microphone_dictating<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    dictating: bool,
) {
    app.state::<VirtualMicrophone>()
        .service
        .set_dictating(dictating);
}

/// Installs the macOS driver, after macOS asks for an administrator. False
/// when that was cancelled.
#[tauri::command]
#[specta::specta]
pub(crate) async fn install_virtual_microphone<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<bool, String> {
    change_driver(app, anlg_virtual_mic::install_driver).await
}

/// Removes the macOS driver, after macOS asks for an administrator.
#[tauri::command]
#[specta::specta]
pub(crate) async fn uninstall_virtual_microphone<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<bool, String> {
    change_driver(app, anlg_virtual_mic::uninstall_driver).await
}

async fn change_driver<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    change: fn() -> Result<bool, String>,
) -> Result<bool, String> {
    let state = app.state::<VirtualMicrophone>();
    let _one = state
        .changing_driver
        .try_lock()
        .map_err(|_| "The driver is already being changed.".to_owned())?;
    tauri::async_runtime::spawn_blocking(change)
        .await
        .map_err(|error| error.to_string())?
}
