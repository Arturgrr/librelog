use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

use tauri::Manager;
use tauri_plugin_store2::Store2PluginExt;
use tauri_plugin_updater::UpdaterExt;
use tauri_specta::Event;

use crate::events::{
    UpdateAvailableEvent, UpdateDownloadFailedEvent, UpdateDownloadProgressEvent,
    UpdateDownloadingEvent, UpdateReadyEvent, UpdatedEvent,
};

static DOWNLOAD_MUTEX: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

static MEETING_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// On Linux only an AppImage replaces itself. RPM and deb installs belong to
// the package manager (the updater would run `pkexec rpm -U` or `dpkg -i`),
// and the release feed lists no packages for them: the app tells them about
// a new version and links to its release page instead. An unbundled build
// (`bundle_type()` is None) has nothing to replace either. A portable copy is a
// folder, and the installer would put Librelog on the computer instead.
pub fn self_update_supported() -> bool {
    if anlg_portable::is_portable() {
        return false;
    }
    !cfg!(target_os = "linux")
        || matches!(
            tauri::utils::platform::bundle_type(),
            Some(tauri::utils::config::BundleType::AppImage)
        )
}

pub struct Updater2<'a, R: tauri::Runtime, M: tauri::Manager<R>> {
    manager: &'a M,
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<'a, R: tauri::Runtime, M: tauri::Manager<R>> Updater2<'a, R, M> {
    pub fn automatic_updates_enabled(&self) -> Result<bool, crate::Error> {
        if anlg_managed_policy::disables(anlg_managed_policy::Feature::Updates) {
            return Ok(false);
        }
        let store = self.manager.store2().scoped_store(crate::PLUGIN_NAME)?;
        let enabled = store
            .get(crate::StoreKey::AutomaticUpdatesEnabled)?
            .unwrap_or(true);
        Ok(enabled)
    }

    pub fn set_automatic_updates_enabled(&self, enabled: bool) -> Result<(), crate::Error> {
        let store = self.manager.store2().scoped_store(crate::PLUGIN_NAME)?;
        store.set(crate::StoreKey::AutomaticUpdatesEnabled, enabled)?;
        Ok(())
    }

    pub fn meeting_active(&self) -> bool {
        MEETING_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_meeting_active(&self, active: bool) {
        MEETING_ACTIVE.store(active, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn get_last_seen_version(&self) -> Result<Option<String>, crate::Error> {
        let store = self.manager.store2().scoped_store(crate::PLUGIN_NAME)?;
        let v = store.get(crate::StoreKey::LastSeenVersion)?;
        Ok(v)
    }

    pub fn set_last_seen_version(&self, version: String) -> Result<(), crate::Error> {
        let store = self.manager.store2().scoped_store(crate::PLUGIN_NAME)?;
        store.set(crate::StoreKey::LastSeenVersion, version)?;
        Ok(())
    }

    pub fn maybe_emit_updated(&self) {
        let current_version = match self.manager.config().version.as_ref() {
            Some(v) => v.clone(),
            None => {
                tracing::warn!("no_version_in_config");
                return;
            }
        };

        let (should_emit, previous) = match self.get_last_seen_version() {
            Ok(Some(last_version)) if !last_version.is_empty() => {
                (last_version != current_version, Some(last_version))
            }
            Ok(_) => (false, None),
            Err(e) => {
                tracing::error!("failed_to_get_last_seen_version: {}", e);
                (false, None)
            }
        };

        if should_emit && let Some(previous) = &previous {
            self.remember_previous(previous, &current_version);
        }

        if should_emit {
            let payload = UpdatedEvent {
                previous,
                current: current_version.clone(),
            };

            if let Err(e) = payload.emit(self.manager.app_handle()) {
                tracing::error!("failed_to_emit_updated_event: {}", e);
            }
        }

        if let Err(e) = self.set_last_seen_version(current_version) {
            tracing::error!("failed_to_update_version: {}", e);
        }
    }

    // An update keeps what it replaced, so it can be reinstalled; going back
    // (or sideways) forgets it, as the newer one is offered as an update.
    fn remember_previous(&self, previous: &str, current: &str) {
        let result = (|| -> Result<(), crate::Error> {
            let store = self.manager.store2().scoped_store(crate::PLUGIN_NAME)?;
            if is_older(previous, current) {
                let schema = store
                    .get::<Option<i64>>(crate::StoreKey::LastSeenSchema)?
                    .flatten();
                store.set(crate::StoreKey::PreviousVersion, previous.to_string())?;
                store.set(crate::StoreKey::PreviousSchema, schema)?;
            } else {
                store.set(crate::StoreKey::PreviousVersion, String::new())?;
                store.set(crate::StoreKey::PreviousSchema, None::<i64>)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            tracing::error!("failed_to_remember_previous_version: {}", e);
        }
    }

    /// Records the newest database migration this build knows, for the
    /// next version to tell whether going back can open the database.
    pub fn note_schema(&self, schema: i64) -> Result<(), crate::Error> {
        let store = self.manager.store2().scoped_store(crate::PLUGIN_NAME)?;
        store.set(crate::StoreKey::LastSeenSchema, schema)?;
        Ok(())
    }

    /// The version this one replaced, when this installation can go back to
    /// it in place.
    pub fn previous_version(&self) -> Result<Option<PreviousVersion>, crate::Error> {
        if !self_update_supported()
            || anlg_managed_policy::disables(anlg_managed_policy::Feature::Updates)
        {
            return Ok(None);
        }
        let store = self.manager.store2().scoped_store(crate::PLUGIN_NAME)?;
        let version: Option<String> = store.get(crate::StoreKey::PreviousVersion)?;
        let current = self.manager.config().version.clone().unwrap_or_default();
        let Some(version) = version.filter(|v| is_older(v, &current)) else {
            return Ok(None);
        };
        let schema = store
            .get::<Option<i64>>(crate::StoreKey::PreviousSchema)?
            .flatten();
        Ok(Some(PreviousVersion { version, schema }))
    }

    /// Downloads the previous version's signed update from its own release,
    /// checks its signature against the app's key, installs it and
    /// relaunches.
    pub async fn roll_back(&self, version: &str) -> Result<(), crate::Error> {
        let previous = self
            .previous_version()?
            .filter(|previous| previous.version == version)
            .ok_or(crate::Error::NoPreviousVersion)?;
        if self.meeting_active() {
            return Err(crate::Error::MeetingActive);
        }
        let config: tauri_plugin_updater::Config = serde_json::from_value(
            self.manager
                .config()
                .plugins
                .0
                .get("updater")
                .cloned()
                .unwrap_or_default(),
        )?;
        let feed = config
            .endpoints
            .iter()
            .find_map(|endpoint| release_feed(endpoint.as_str(), &previous.version))
            .ok_or_else(|| crate::Error::NoReleaseFeed(previous.version.clone()))?;
        let url = feed
            .parse()
            .map_err(|_| crate::Error::NoReleaseFeed(previous.version.clone()))?;
        let target = previous.version.clone();
        let update = self
            .manager
            .updater_builder()
            .endpoints(vec![url])?
            .version_comparator(move |_, remote| remote.version.to_string() == target)
            .build()?
            .check()
            .await?
            .ok_or(crate::Error::UpdateNotAvailable)?;
        if update.version != previous.version {
            return Err(crate::Error::VersionMismatch {
                expected: previous.version,
                actual: update.version,
            });
        }

        let app_handle = self.manager.app_handle().clone();
        let version_string = previous.version.clone();
        let _ = UpdateDownloadingEvent {
            version: version_string.clone(),
        }
        .emit(&app_handle);
        let bytes = update
            .download(
                |chunk_length, content_length| {
                    let _ = UpdateDownloadProgressEvent {
                        version: version_string.clone(),
                        chunk_length: chunk_length as u64,
                        content_length,
                    }
                    .emit(&app_handle);
                },
                || {},
            )
            .await?;
        if self.meeting_active() {
            return Err(crate::Error::MeetingActive);
        }
        let _ = self.manager.store2().save();
        update.install(&bytes)?;
        self.manager.app_handle().restart();
    }

    fn get_cached_update_bytes(&self, version: &str) -> Result<Vec<u8>, crate::Error> {
        let cache_path =
            get_cache_path(self.manager, version).ok_or(crate::Error::CachePathUnavailable)?;

        if !cache_path.exists() {
            return Err(crate::Error::CachedUpdateNotFound);
        }

        let bytes = std::fs::read(&cache_path)?;
        Ok(bytes)
    }

    pub async fn check(&self) -> Result<Option<String>, crate::Error> {
        if anlg_managed_policy::disables(anlg_managed_policy::Feature::Updates) {
            return Ok(None);
        }
        let updater = self.manager.updater()?;
        let update = updater.check().await?;
        let version = update.map(|u| u.version);

        // install_and_relaunch never returns, so this periodic check is the
        // only place stale cached bins can be cleaned up. A running download
        // owns its partial file, so pruning waits for the next check.
        if let Ok(_download_guard) = DOWNLOAD_MUTEX.try_lock() {
            prune_cached_updates(self.manager, version.as_deref());
        }

        if let Some(version) = &version {
            if self.has_cached_update(version) {
                let _ = UpdateReadyEvent {
                    version: version.clone(),
                }
                .emit(self.manager.app_handle());
            } else {
                let _ = UpdateAvailableEvent {
                    version: version.clone(),
                }
                .emit(self.manager.app_handle());
            }
        }

        Ok(version)
    }

    pub fn has_cached_update(&self, version: &str) -> bool {
        get_cache_path(self.manager, version)
            .map(|p| p.exists())
            .unwrap_or(false)
    }

    pub async fn download(&self, version: &str) -> Result<(), crate::Error> {
        anlg_managed_policy::check(anlg_managed_policy::Feature::Updates)?;
        if semver::Version::parse(version).is_err() {
            return Err(crate::Error::InvalidVersion(version.to_string()));
        }
        if !self_update_supported() {
            return Err(crate::Error::SelfUpdateUnsupported);
        }
        let _download_guard = DOWNLOAD_MUTEX.lock().await;

        if self.has_cached_update(version) {
            let _ = UpdateReadyEvent {
                version: version.to_string(),
            }
            .emit(self.manager.app_handle());
            return Ok(());
        }

        let updater = self.manager.updater()?;
        let update = updater
            .check()
            .await?
            .ok_or(crate::Error::UpdateNotAvailable)?;

        if update.version != version {
            return Err(crate::Error::VersionMismatch {
                expected: version.to_string(),
                actual: update.version,
            });
        }

        let _ = UpdateDownloadingEvent {
            version: version.to_string(),
        }
        .emit(self.manager.app_handle());

        let app_handle = self.manager.app_handle().clone();
        let version_string = version.to_string();
        let result: Result<(), crate::Error> = async {
            let config: tauri_plugin_updater::Config = serde_json::from_value(
                self.manager
                    .config()
                    .plugins
                    .0
                    .get("updater")
                    .cloned()
                    .unwrap_or_default(),
            )?;
            let mut client = reqwest::ClientBuilder::new()
                .user_agent(concat!(
                    env!("CARGO_PKG_NAME"),
                    "/",
                    env!("CARGO_PKG_VERSION")
                ))
                .danger_accept_invalid_certs(config.dangerous_accept_invalid_certs)
                .danger_accept_invalid_hostnames(config.dangerous_accept_invalid_hostnames);
            if let Some(timeout) = update.timeout {
                client = client.timeout(timeout);
            }
            if update.no_proxy {
                client = client.no_proxy();
            } else if let Some(proxy) = &update.proxy {
                client = client.proxy(reqwest::Proxy::all(proxy.as_str())?);
            }
            let cache_path =
                get_cache_path(self.manager, version).ok_or(crate::Error::CachePathUnavailable)?;
            crate::download::download_to_path(
                client,
                &update.download_url,
                &update.headers,
                &update.signature,
                &config.pubkey,
                &cache_path,
                |chunk_length, content_length| {
                    let _ = UpdateDownloadProgressEvent {
                        version: version_string.clone(),
                        chunk_length,
                        content_length,
                    }
                    .emit(&app_handle);
                },
            )
            .await?;
            tracing::debug!("cached_update: {:?}", cache_path);
            Ok(())
        }
        .await;

        if let Err(e) = &result {
            tracing::error!("download_failed: {}", e);
            let _ = UpdateDownloadFailedEvent {
                version: version.to_string(),
            }
            .emit(self.manager.app_handle());
            return Err(result.unwrap_err());
        }

        let _ = UpdateReadyEvent {
            version: version.to_string(),
        }
        .emit(self.manager.app_handle());

        Ok(())
    }

    // Install and relaunch are one operation so no caller can install without
    // completing the required restart. The restart only happens after a
    // successful install; any earlier failure returns without restarting.
    //
    // The cached artifact may be older than the latest release (daily releases
    // outpace app opens); installing it still moves the app forward, and the
    // relaunched process downloads the newer one. The newer-than-current guard
    // is what prevents an install/relaunch loop, since the installed artifact
    // stays cached until check() prunes it.
    pub async fn install_and_relaunch(&self, version: &str) -> Result<(), crate::Error> {
        anlg_managed_policy::check(anlg_managed_policy::Feature::Updates)?;
        if !self_update_supported() {
            return Err(crate::Error::SelfUpdateUnsupported);
        }
        let current = self.manager.config().version.clone().unwrap_or_default();
        let is_newer = match (
            semver::Version::parse(version),
            semver::Version::parse(&current),
        ) {
            (Ok(cached), Ok(current)) => cached > current,
            _ => false,
        };
        if !is_newer {
            return Err(crate::Error::UpdateNotNewer {
                version: version.to_string(),
                current,
            });
        }

        if self.meeting_active() {
            return Err(crate::Error::MeetingActive);
        }

        let bytes = self.get_cached_update_bytes(version)?;

        // The check only supplies the platform install plumbing; download()
        // publishes the cached file only after verifying its signature.
        let updater = self.manager.updater()?;
        let mut update = updater
            .check()
            .await?
            .ok_or(crate::Error::UpdateNotAvailable)?;
        update.version = version.to_string();

        let _ = self.manager.store2().save();

        // One may have started while the update server answered.
        if self.meeting_active() {
            return Err(crate::Error::MeetingActive);
        }
        update.install(&bytes)?;
        self.manager.app_handle().restart();
    }

    /// Installs an update already downloaded as the app quits, without
    /// relaunching it, so the next start is the new version. Nothing is
    /// installed while a meeting records, when automatic updates are off, or
    /// when the update server can't be reached within a few seconds.
    pub async fn install_on_quit(&self) -> Result<Option<String>, crate::Error> {
        if !self_update_supported()
            || self.meeting_active()
            || !self.automatic_updates_enabled().unwrap_or(false)
        {
            return Ok(None);
        }
        let Some(dir) = get_updates_dir(self.manager) else {
            return Ok(None);
        };
        let current = self.manager.config().version.clone().unwrap_or_default();
        let Some(version) = newest_cached_update(&dir, &current) else {
            return Ok(None);
        };
        let bytes = self.get_cached_update_bytes(&version)?;
        let updater = self.manager.updater()?;
        let Ok(checked) = tokio::time::timeout(QUIT_CHECK_TIMEOUT, updater.check()).await else {
            tracing::warn!("install_on_quit: update check timed out");
            return Ok(None);
        };
        let Some(mut update) = checked? else {
            return Ok(None);
        };
        update.version = version.clone();
        let _ = self.manager.store2().save();
        update.install(&bytes)?;
        tracing::info!("installed_on_quit: {version}");
        Ok(Some(version))
    }
}

const QUIT_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);

/// The newest downloaded update in `dir` that is newer than `current`.
fn newest_cached_update(dir: &Path, current: &str) -> Option<String> {
    let current = semver::Version::parse(current).ok()?;
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("bin") {
                return None;
            }
            semver::Version::parse(path.file_stem()?.to_str()?).ok()
        })
        .filter(|version| *version > current)
        .max()
        .map(|version| version.to_string())
}

pub trait Updater2PluginExt<R: tauri::Runtime> {
    fn updater2(&self) -> Updater2<'_, R, Self>
    where
        Self: tauri::Manager<R> + Sized;
}

impl<R: tauri::Runtime, T: tauri::Manager<R>> Updater2PluginExt<R> for T {
    fn updater2(&self) -> Updater2<'_, R, Self>
    where
        Self: Sized,
    {
        Updater2 {
            manager: self,
            _runtime: std::marker::PhantomData,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
pub struct PreviousVersion {
    pub version: String,
    /// The newest database migration it knew; None when it didn't record it.
    pub schema: Option<i64>,
}

fn is_older(version: &str, current: &str) -> bool {
    match (
        semver::Version::parse(version),
        semver::Version::parse(current),
    ) {
        (Ok(version), Ok(current)) => version < current,
        _ => false,
    }
}

/// The release feed of `version`: the configured feed of the latest GitHub
/// release, pointed at that version's own release, whose `latest.json`
/// lists its signed updates.
fn release_feed(latest: &str, version: &str) -> Option<String> {
    semver::Version::parse(version).ok()?;
    let (repo, file) = latest.split_once("/releases/latest/download/")?;
    Some(format!(
        "{repo}/releases/download/desktop_v{version}/{file}"
    ))
}

fn get_updates_dir<R: tauri::Runtime, M: tauri::Manager<R>>(manager: &M) -> Option<PathBuf> {
    manager
        .app_handle()
        .path()
        .app_cache_dir()
        .ok()
        .map(|p: PathBuf| p.join("updates"))
}

fn get_cache_path<R: tauri::Runtime, M: tauri::Manager<R>>(
    manager: &M,
    version: &str,
) -> Option<PathBuf> {
    cache_file(&get_updates_dir(manager)?, version)
}

/// The cached download of `version` in `dir`, for a version that is a
/// semver and so cannot name a path outside it.
fn cache_file(dir: &Path, version: &str) -> Option<PathBuf> {
    semver::Version::parse(version).ok()?;
    Some(dir.join(format!("{version}.bin")))
}

fn prune_cached_updates<R: tauri::Runtime, M: tauri::Manager<R>>(manager: &M, keep: Option<&str>) {
    if let Some(dir) = get_updates_dir(manager) {
        prune_updates_dir(&dir, keep);
    }
}

fn prune_updates_dir(dir: &Path, keep: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("bin" | "part" | "identity")
        ) {
            continue;
        }
        if keep.is_some() && path.file_stem().and_then(|s| s.to_str()) == keep {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => tracing::info!("pruned_cached_update: {:?}", path),
            Err(e) => tracing::warn!("failed_to_prune_cached_update: {:?}: {}", path, e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cache_file, is_older, newest_cached_update, prune_updates_dir, release_feed};

    #[test]
    fn quitting_installs_only_the_newest_downloaded_update_newer_than_this_one() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "0.17.0.bin",
            "0.18.0-beta.1.bin",
            "0.18.0-beta.2.part",
            "notes.bin",
        ] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        assert_eq!(
            newest_cached_update(dir.path(), "0.17.0").as_deref(),
            Some("0.18.0-beta.1")
        );
        assert_eq!(newest_cached_update(dir.path(), "0.18.0"), None);
    }

    #[test]
    fn going_back_reads_the_previous_release_feed_and_only_for_a_semver() {
        let latest = "https://github.com/Arturgrr/librelog/releases/latest/download/latest.json";
        assert_eq!(
            release_feed(latest, "0.16.0-beta.1").as_deref(),
            Some(
                "https://github.com/Arturgrr/librelog/releases/download/desktop_v0.16.0-beta.1/latest.json"
            )
        );
        assert_eq!(release_feed(latest, "../x"), None);
        assert_eq!(
            release_feed("https://example.com/feed.json", "0.16.0"),
            None
        );
    }

    #[test]
    fn only_an_older_version_is_one_to_go_back_to() {
        assert!(is_older("0.16.0", "0.17.0-beta.1"));
        assert!(is_older("0.17.0-beta.1", "0.17.0"));
        assert!(!is_older("0.17.0", "0.17.0"));
        assert!(!is_older("0.18.0", "0.17.0"));
        assert!(!is_older("latest", "0.17.0"));
    }

    fn write_bins(dir: &std::path::Path, versions: &[&str]) {
        for v in versions {
            std::fs::write(dir.join(format!("{v}.bin")), b"update").unwrap();
        }
    }

    #[test]
    fn prune_keeps_only_the_kept_version_and_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        write_bins(dir.path(), &["1.4.1", "1.4.2", "1.4.8"]);
        std::fs::write(dir.path().join("notes.txt"), b"keep").unwrap();
        std::fs::write(dir.path().join("1.4.8.part"), b"partial").unwrap();
        std::fs::write(dir.path().join("1.4.1.part"), b"partial").unwrap();
        std::fs::write(dir.path().join("1.4.1.identity"), b"identity").unwrap();

        prune_updates_dir(dir.path(), Some("1.4.8"));

        assert!(dir.path().join("1.4.8.bin").exists());
        assert!(dir.path().join("notes.txt").exists());
        assert!(dir.path().join("1.4.8.part").exists());
        assert!(!dir.path().join("1.4.1.part").exists());
        assert!(!dir.path().join("1.4.1.identity").exists());
        assert!(!dir.path().join("1.4.1.bin").exists());
        assert!(!dir.path().join("1.4.2.bin").exists());
    }

    #[test]
    fn prune_without_keep_removes_all_bins() {
        let dir = tempfile::tempdir().unwrap();
        write_bins(dir.path(), &["1.4.1", "1.4.2"]);

        prune_updates_dir(dir.path(), None);

        assert!(!dir.path().join("1.4.1.bin").exists());
        assert!(!dir.path().join("1.4.2.bin").exists());
    }

    #[test]
    fn only_a_semver_names_a_cached_update() {
        let dir = std::path::Path::new("/cache/updates");
        assert_eq!(
            cache_file(dir, "0.11.0-beta.1"),
            Some(dir.join("0.11.0-beta.1.bin"))
        );
        for version in ["", "latest", "../../secret", "1.0.0/../../x", "1.0"] {
            assert_eq!(cache_file(dir, version), None, "{version}");
        }
    }
}
