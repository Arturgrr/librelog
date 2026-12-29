use std::path::{Path, PathBuf};

use semver::Version;

/// The cached download of `version` in `dir`, for a version that is a
/// semver and so cannot name a path outside it.
pub fn cache_file(dir: &Path, version: &str) -> Option<PathBuf> {
    Version::parse(version).ok()?;
    Some(dir.join(format!("{version}.bin")))
}

/// The newest downloaded update in `dir` that is newer than `current`.
pub fn newest_cached(dir: &Path, current: &str) -> Option<String> {
    let current = Version::parse(current).ok()?;
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("bin") {
                return None;
            }
            Version::parse(path.file_stem()?.to_str()?).ok()
        })
        .filter(|version| *version > current)
        .max()
        .map(|version| version.to_string())
}

/// Deletes the downloads of every version but `keep`.
pub fn prune(dir: &Path, keep: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("bin" | "part" | "identity" | "sig")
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

pub fn is_older(version: &str, current: &str) -> bool {
    match (Version::parse(version), Version::parse(current)) {
        (Ok(version), Ok(current)) => version < current,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{cache_file, is_older, newest_cached, prune};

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
            newest_cached(dir.path(), "0.17.0").as_deref(),
            Some("0.18.0-beta.1")
        );
        assert_eq!(newest_cached(dir.path(), "0.18.0"), None);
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

        prune(dir.path(), Some("1.4.8"));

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

        prune(dir.path(), None);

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
