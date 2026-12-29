//! What the system lets the app do: asking for it, reading it and guiding the
//! person to where it is given. On macOS, `request` waits for the answer.

mod assistant;
mod error;
mod guidance;
mod models;

use anlg_audio::AudioProvider;

pub use assistant::{
    dismiss_current as close_assistant,
    labels::{AssistantLabels, set_labels},
    open_assisted,
};
pub use error::*;
pub use guidance::{PermissionGuidance, SettingsGuidance};
pub use models::*;

#[cfg(target_os = "macos")]
use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
#[cfg(target_os = "macos")]
use objc2_event_kit::{EKEntityType, EKEventStore};

/// Blocking status probe for the permissions the assistant overlay watches.
///
/// The overlay polls from a main-thread timer. Returns `None` when a permission
/// has no quick probe.
#[cfg(target_os = "macos")]
pub(crate) fn assisted_status(permission: Permission) -> Option<PermissionStatus> {
    match permission {
        Permission::Accessibility => {
            Some(macos_accessibility_client::accessibility::application_is_trusted().into())
        }
        _ => None,
    }
}

#[cfg(target_os = "macos")]
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDCheckAccess(request_type: u32) -> u32;
    fn IOHIDRequestAccess(request_type: u32) -> bool;
}

#[cfg(target_os = "macos")]
const K_IOHID_REQUEST_TYPE_LISTEN_EVENT: u32 = 1;

#[cfg(target_os = "macos")]
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

fn needed(audio: Option<&dyn AudioProvider>) -> Result<&dyn AudioProvider> {
    audio.ok_or(Error::NoAudioProvider)
}

/// Opens where the permission is given, with the assistant over it when the
/// person has to add the app to a list.
pub fn open(permission: Permission) -> Result<()> {
    // Assisted panes need the user to add the app to a list themselves, so a
    // bare deep link drops them into Settings with no idea what to do next.
    if permission.settings_guidance().is_assisted() && open_assisted(permission)? {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    open_privacy_settings(permission.settings_guidance().anchor())?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn open_privacy_settings(anchor: &str) -> Result<()> {
    let [extension, preference] = guidance::privacy_settings_deep_link_urls(anchor);
    let urls = [
        extension,
        preference,
        "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension".to_string(),
        "x-apple.systempreferences:com.apple.preference.security".to_string(),
    ];
    let mut last_error = None;
    for url in urls {
        match std::process::Command::new("open").arg(&url).status() {
            Ok(status) if status.success() => return Ok(()),
            Ok(_) => {
                last_error = Some(std::io::Error::other(format!("failed to open {url}")));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error
        .unwrap_or_else(|| std::io::Error::other("failed to open System Settings"))
        .into())
}

#[cfg(target_os = "macos")]
pub fn check(
    permission: Permission,
    audio: Option<&dyn AudioProvider>,
) -> Result<PermissionStatus> {
    let status = match permission {
        Permission::Reminders => {
            unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Reminder) }.into()
        }
        Permission::Microphone => {
            unsafe { AVCaptureDevice::authorizationStatusForMediaType(AVMediaTypeAudio.unwrap()) }
                .into()
        }
        Permission::SystemAudio => system_audio(audio)?,
        Permission::ScreenRecording => screen_recording(),
        Permission::Accessibility => {
            macos_accessibility_client::accessibility::application_is_trusted().into()
        }
        Permission::InputMonitoring => {
            (unsafe { IOHIDCheckAccess(K_IOHID_REQUEST_TYPE_LISTEN_EVENT) } as isize).into()
        }
    };
    tracing::debug!(?permission, ?status);
    Ok(status)
}

#[cfg(all(target_os = "macos", feature = "private-tcc"))]
fn system_audio(_: Option<&dyn AudioProvider>) -> Result<PermissionStatus> {
    Ok(anlg_tcc::audio_capture_permission_status().into())
}

#[cfg(all(target_os = "macos", not(feature = "private-tcc")))]
fn system_audio(audio: Option<&dyn AudioProvider>) -> Result<PermissionStatus> {
    Ok(needed(audio)?.probe_speaker().is_ok().into())
}

#[cfg(all(target_os = "macos", feature = "private-tcc"))]
fn screen_recording() -> PermissionStatus {
    anlg_tcc::screen_capture_permission_status().into()
}

#[cfg(all(target_os = "macos", not(feature = "private-tcc")))]
fn screen_recording() -> PermissionStatus {
    objc2_core_graphics::CGPreflightScreenCaptureAccess().into()
}

/// Outside macOS nothing is granted by name: what can be heard is allowed.
#[cfg(not(target_os = "macos"))]
pub fn check(
    permission: Permission,
    audio: Option<&dyn AudioProvider>,
) -> Result<PermissionStatus> {
    Ok(match permission {
        Permission::Microphone => needed(audio)?.probe_mic(None).is_ok().into(),
        Permission::SystemAudio => needed(audio)?.probe_speaker().is_ok().into(),
        _ => PermissionStatus::Denied,
    })
}

pub fn request(permission: Permission, audio: Option<&dyn AudioProvider>) -> Result<()> {
    match permission {
        Permission::SystemAudio => {
            let audio = needed(audio)?;
            let stop = audio.play_silence();
            audio.probe_speaker()?;
            let _ = stop.send(());
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        Permission::Microphone => Ok(needed(audio)?.probe_mic(None)?),
        #[cfg(target_os = "macos")]
        other => {
            request_of_the_system(other);
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
fn request_of_the_system(permission: Permission) {
    use objc2::runtime::Bool;

    match permission {
        Permission::Reminders => {
            let event_store = unsafe { EKEventStore::new() };
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let completion = block2::RcBlock::new(
                move |granted: Bool, _error: *mut objc2_foundation::NSError| {
                    let _ = tx.send(granted.as_bool());
                },
            );
            unsafe {
                event_store
                    .requestFullAccessToRemindersWithCompletion(&*completion as *const _ as *mut _)
            };
            let _ = rx.recv_timeout(ANSWER_WITHIN);
        }
        Permission::Microphone => {
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let completion = block2::RcBlock::new(move |granted: Bool| {
                let _ = tx.send(granted.as_bool());
            });
            unsafe {
                AVCaptureDevice::requestAccessForMediaType_completionHandler(
                    AVMediaTypeAudio.unwrap(),
                    &completion,
                );
            }
            let _ = rx.recv_timeout(ANSWER_WITHIN);
        }
        Permission::ScreenRecording => {
            #[cfg(feature = "private-tcc")]
            let _ = anlg_tcc::request_screen_capture_permission();
            #[cfg(not(feature = "private-tcc"))]
            let _ = objc2_core_graphics::CGRequestScreenCaptureAccess();
        }
        Permission::Accessibility => {
            macos_accessibility_client::accessibility::application_is_trusted_with_prompt();
        }
        Permission::InputMonitoring => {
            unsafe { IOHIDRequestAccess(K_IOHID_REQUEST_TYPE_LISTEN_EVENT) };
        }
        Permission::SystemAudio => {}
    }
}
