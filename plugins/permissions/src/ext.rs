use std::sync::Arc;

use anlg_permissions::{Permission, PermissionGuidance, PermissionStatus};

#[cfg(all(target_os = "macos", feature = "private-tcc"))]
fn should_check_via_sidecar(permission: Permission) -> bool {
    // Accessibility trust is process-scoped, so a helper cannot report the app's status.
    !matches!(permission, Permission::Accessibility)
}

pub struct Permissions<'a, R: tauri::Runtime, M: tauri::Manager<R>> {
    #[allow(dead_code)]
    manager: &'a M,
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<'a, R: tauri::Runtime, M: tauri::Manager<R>> Permissions<'a, R, M> {
    fn audio_provider(&self) -> Option<Arc<dyn anlg_audio::AudioProvider>> {
        self.manager
            .try_state::<Arc<dyn anlg_audio::AudioProvider>>()
            .map(|s| Arc::clone(&*s))
    }

    pub fn guidance(&self, permission: Permission) -> PermissionGuidance {
        permission.settings_guidance().into()
    }

    /// Dismiss the assisted drag overlay, if one is showing.
    pub fn close_assistant(&self) -> Result<(), crate::Error> {
        anlg_permissions::close_assistant();
        Ok(())
    }

    pub async fn open(&self, permission: Permission) -> Result<(), crate::Error> {
        Ok(anlg_permissions::open(permission)?)
    }

    pub async fn check(&self, permission: Permission) -> Result<PermissionStatus, crate::Error> {
        #[cfg(all(target_os = "macos", feature = "private-tcc"))]
        {
            if should_check_via_sidecar(permission) {
                if let Some(status) = self.check_sidecar(permission).await {
                    return Ok(status);
                }

                tracing::warn!(
                    ?permission,
                    "sidecar unavailable, falling back to in-process check"
                );
            }
        }

        Ok(anlg_permissions::check(
            permission,
            self.audio_provider().as_deref(),
        )?)
    }

    #[cfg(all(target_os = "macos", feature = "private-tcc"))]
    async fn check_sidecar(&self, permission: Permission) -> Option<PermissionStatus> {
        use tauri_plugin_sidecar2::Sidecar2PluginExt;

        let arg = match permission {
            Permission::Reminders => "reminders",
            Permission::Microphone => "microphone",
            Permission::SystemAudio => "systemAudio",
            Permission::ScreenRecording => "screenRecording",
            Permission::Accessibility => "accessibility",
            Permission::InputMonitoring => "inputMonitoring",
        };

        let cmd = self
            .manager
            .sidecar2()
            .sidecar("check-permissions")
            .ok()?
            .args([arg]);

        let output = cmd.output().await.ok()?;

        if !output.status.success() {
            tracing::warn!(
                status = ?output.status,
                stderr = %String::from_utf8_lossy(&output.stderr),
                "check-permissions binary failed"
            );
            return None;
        }

        let value = String::from_utf8(output.stdout).ok()?;
        let value = value.trim();

        let status = match permission {
            Permission::Reminders => match value {
                "notDetermined" => PermissionStatus::NeverRequested,
                "fullAccess" => PermissionStatus::Authorized,
                _ => PermissionStatus::Denied,
            },
            Permission::Microphone => match value {
                "notDetermined" => PermissionStatus::NeverRequested,
                "authorized" => PermissionStatus::Authorized,
                _ => PermissionStatus::Denied,
            },
            Permission::SystemAudio => match value {
                "notDetermined" => PermissionStatus::NeverRequested,
                "authorized" => PermissionStatus::Authorized,
                _ => PermissionStatus::Denied,
            },
            Permission::ScreenRecording => match value {
                "notDetermined" => PermissionStatus::NeverRequested,
                "authorized" => PermissionStatus::Authorized,
                _ => PermissionStatus::Denied,
            },
            Permission::Accessibility => match value {
                "trusted" => PermissionStatus::Authorized,
                _ => PermissionStatus::Denied,
            },
            Permission::InputMonitoring => match value {
                "notDetermined" => PermissionStatus::NeverRequested,
                "authorized" => PermissionStatus::Authorized,
                _ => PermissionStatus::Denied,
            },
        };

        tracing::debug!(permission = arg, %value, ?status, "check via sidecar");
        Some(status)
    }

    pub async fn request(&self, permission: Permission) -> Result<(), crate::Error> {
        Ok(anlg_permissions::request(
            permission,
            self.audio_provider().as_deref(),
        )?)
    }

    pub async fn reset(&self, permission: Permission) -> Result<(), crate::Error> {
        #[cfg(target_os = "macos")]
        self.reset_tcc(match permission {
            Permission::Reminders => "Reminders",
            Permission::Microphone => "Microphone",
            Permission::SystemAudio => "AudioCapture",
            Permission::ScreenRecording => "ScreenCapture",
            Permission::Accessibility => "Accessibility",
            Permission::InputMonitoring => "ListenEvent",
        })
        .await;
        #[cfg(not(target_os = "macos"))]
        let _ = permission;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    async fn reset_tcc(&self, service: &str) {
        #[cfg(not(feature = "private-tcc"))]
        {
            tracing::info!(service, "TCC reset is unavailable in the sandboxed build");
            return;
        }

        #[cfg(feature = "private-tcc")]
        {
            use tauri_plugin_shell::ShellExt;

            let bundle_id = if cfg!(debug_assertions) {
                match anlg_bundle::get_ancestor_bundle_id() {
                    Some(id) => {
                        tracing::info!(service, bundle_id = %id, "resolving_ancestor_bundle_id");
                        id
                    }
                    None => {
                        tracing::warn!(service, "skipping_tcc_reset");
                        return;
                    }
                }
            } else {
                self.manager.config().identifier.clone()
            };

            let _ = self
                .manager
                .shell()
                .command("tccutil")
                .args(["reset", service, &bundle_id])
                .output()
                .await;
        }
    }
}

pub trait PermissionsPluginExt<R: tauri::Runtime> {
    fn permissions(&self) -> Permissions<'_, R, Self>
    where
        Self: tauri::Manager<R> + Sized;
}

impl<R: tauri::Runtime, T: tauri::Manager<R>> PermissionsPluginExt<R> for T {
    fn permissions(&self) -> Permissions<'_, R, Self>
    where
        Self: Sized,
    {
        Permissions {
            manager: self,
            _runtime: std::marker::PhantomData,
        }
    }
}

#[cfg(all(test, target_os = "macos", feature = "private-tcc"))]
mod tests {
    use super::*;

    #[test]
    fn accessibility_check_bypasses_sidecar() {
        assert!(!should_check_via_sidecar(Permission::Accessibility));
    }

    #[test]
    fn other_permission_checks_keep_using_sidecar() {
        for permission in [
            Permission::Reminders,
            Permission::Microphone,
            Permission::SystemAudio,
            Permission::ScreenRecording,
            Permission::InputMonitoring,
        ] {
            assert!(should_check_via_sidecar(permission));
        }
    }
}
