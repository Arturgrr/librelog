//! Speech models already on this computer: whisper.cpp and transcribe.cpp
//! files in the Hugging Face hub cache (`$HF_HUB_CACHE`, else
//! `$HF_HOME/hub`, else `~/.cache/huggingface/hub`). From Hex's
//! `src/transcription/found_models.rs` and `custom_models.rs` (MIT,
//! Copyright (c) 2026 Christopher Langton).
//!
//! A scan reads directory entries, sizes and a file's first four bytes, never
//! a whole model, and nothing inside the cache is written or deleted. A file
//! that is a catalog model is checked against its pinned SHA-256 before it
//! becomes that model; any other file is used in place, unverified.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

use anlg_gguf_model::GgufModel;

use crate::{CustomSttModelFormat, Error};

const GGUF_MAGIC: &[u8; 4] = b"GGUF";
/// whisper.cpp's `ggml` magic, `0x67676d6c` little-endian.
const GGML_MAGIC: &[u8; 4] = b"lmgg";
/// Repositories keep model files at the top or one folder down.
const MAX_DEPTH: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FoundSttModel {
    /// The snapshot path, which an unverified file is used from.
    pub path: String,
    /// `owner/name`, from the cache folder `models--owner--name`.
    pub repository: String,
    /// The commit the snapshot was downloaded at.
    pub revision: String,
    /// The path inside the repository.
    pub file_name: String,
    pub size_bytes: u64,
    pub format: CustomSttModelFormat,
    /// The catalog model with this repository, file name and size, or this
    /// blob's SHA-256: its pinned hash is checked before it is used.
    pub model: Option<GgufModel>,
}

/// The hub cache folder, from the variables the Hugging Face libraries read.
pub fn hub_dir(var: impl Fn(&str) -> Option<OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    let from_env = |name: &str| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    from_env("HF_HUB_CACHE")
        .or_else(|| from_env("HF_HOME").map(|home| home.join("hub")))
        .or_else(|| from_env("XDG_CACHE_HOME").map(|cache| cache.join("huggingface").join("hub")))
        .or_else(|| home.map(|home| home.join(".cache").join("huggingface").join("hub")))
}

pub fn scan(hub: &Path) -> Vec<FoundSttModel> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let Ok(repositories) = std::fs::read_dir(hub) else {
        return found;
    };
    for repository in repositories.flatten() {
        let folder = repository.file_name().to_string_lossy().into_owned();
        let Some(name) = folder.strip_prefix("models--") else {
            continue;
        };
        let repository_name = name.replacen("--", "/", 1);
        let Ok(snapshots) = std::fs::read_dir(repository.path().join("snapshots")) else {
            continue;
        };
        for snapshot in snapshots.flatten() {
            let revision = snapshot.file_name().to_string_lossy().into_owned();
            let mut files = Vec::new();
            collect(&snapshot.path(), Path::new(""), 0, &mut files);
            for (path, file_name) in files {
                // Snapshots of several commits link to one blob.
                let Ok(blob) = std::fs::canonicalize(&path) else {
                    continue;
                };
                if !seen.insert(blob.clone()) {
                    continue;
                }
                if let Some(model) = read(&path, &blob, &repository_name, &revision, file_name) {
                    found.push(model);
                }
            }
        }
    }
    found.sort_by(|left, right| {
        left.model
            .is_none()
            .cmp(&right.model.is_none())
            .then_with(|| left.repository.cmp(&right.repository))
            .then_with(|| left.file_name.cmp(&right.file_name))
    });
    found
}

fn collect(directory: &Path, relative: &Path, depth: usize, files: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = relative.join(entry.file_name());
        if path.is_dir() {
            if depth + 1 < MAX_DEPTH {
                collect(&path, &name, depth + 1, files);
            }
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension, "gguf" | "bin"))
        {
            files.push((path, name.to_string_lossy().replace('\\', "/")));
        }
    }
}

fn read(
    path: &Path,
    blob: &Path,
    repository: &str,
    revision: &str,
    file_name: String,
) -> Option<FoundSttModel> {
    let size_bytes = std::fs::metadata(blob).ok()?.len();
    let mut magic = [0u8; 4];
    std::fs::File::open(blob)
        .and_then(|mut file| file.read_exact(&mut magic))
        .ok()?;
    let format = match &magic {
        GGUF_MAGIC => CustomSttModelFormat::Gguf,
        GGML_MAGIC => CustomSttModelFormat::Ggml,
        _ => return None,
    };
    // The cache names a blob after its SHA-256 where it can link to it.
    let blob_sha256 = blob
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| name.len() == 64 && name.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let model = GgufModel::ALL.iter().copied().find(|model| {
        model.artifacts().any(|artifact| {
            artifact.bytes == size_bytes
                && ((artifact.repository == repository && artifact.filename == file_name)
                    || blob_sha256.is_some_and(|sha| sha.eq_ignore_ascii_case(artifact.sha256)))
        })
    });
    Some(FoundSttModel {
        path: path.to_str()?.to_owned(),
        repository: repository.to_owned(),
        revision: revision.to_owned(),
        file_name,
        size_bytes,
        format,
        model,
    })
}

/// Makes `source` the catalog `model`'s file under `models_base` once its
/// SHA-256 matches the pinned one: a hard link where both are on one volume,
/// so it takes no space (cache blobs never change in place, and removing the
/// model removes only the link), else a copy. A link to the cache would
/// break when the cache is cleared; the copy is what a download would write.
pub fn import(source: &Path, model: GgufModel, models_base: &Path) -> Result<(), Error> {
    let source = std::fs::canonicalize(source)
        .map_err(|error| Error::InvalidModelPath(format!("Model file is unavailable: {error}")))?;
    let size = std::fs::metadata(&source)
        .map_err(|error| Error::InvalidModelPath(format!("Model file is unavailable: {error}")))?
        .len();
    let sha256 = anlg_model_downloader::sha256_hex(&source).map_err(|error| {
        Error::InvalidModelPath(format!("Could not read the model file: {error}"))
    })?;
    let artifact = model
        .artifacts()
        .find(|artifact| size == artifact.bytes && sha256.eq_ignore_ascii_case(artifact.sha256))
        .ok_or_else(|| {
            Error::InvalidModelPath(
                "The file is not the one Librelog downloads for this model".to_string(),
            )
        })?;
    let destination = models_base.join(artifact.relative_path());
    if destination.is_file() {
        return Ok(());
    }
    let parent = destination
        .parent()
        .ok_or_else(|| Error::InvalidModelPath("No folder for the model".to_string()))?;
    std::fs::create_dir_all(parent).map_err(|error| Error::InvalidModelPath(error.to_string()))?;
    let partial = destination.with_extension("importing");
    let _ = std::fs::remove_file(&partial);
    std::fs::hard_link(&source, &partial)
        .or_else(|_| std::fs::copy(&source, &partial).map(|_| ()))
        .and_then(|()| std::fs::rename(&partial, &destination))
        .map_err(|error| {
            let _ = std::fs::remove_file(&partial);
            Error::InvalidModelPath(format!("Could not add the model: {error}"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hub_cache_follows_hf_hub_cache_then_hf_home_then_the_home_cache() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let home = Some(PathBuf::from("/home/me"));
        assert_eq!(
            hub_dir(
                vars(&[("HF_HUB_CACHE", "/hub"), ("HF_HOME", "/hf")]),
                home.clone()
            ),
            Some(PathBuf::from("/hub"))
        );
        assert_eq!(
            hub_dir(
                vars(&[("HF_HUB_CACHE", ""), ("HF_HOME", "/hf")]),
                home.clone()
            ),
            Some(PathBuf::from("/hf/hub"))
        );
        assert_eq!(
            hub_dir(vars(&[]), home),
            Some(PathBuf::from("/home/me/.cache/huggingface/hub"))
        );
    }

    fn snapshot(hub: &Path, repository: &str, revision: &str) -> PathBuf {
        let folder = hub
            .join(format!("models--{}", repository.replace('/', "--")))
            .join("snapshots")
            .join(revision);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_scan_finds_speech_model_files_by_their_header_and_matches_catalog_ones() {
        let hub = tempfile::tempdir().unwrap();
        let whisper = GgufModel::WhisperLargeV3Turbo.artifact();
        let catalog = snapshot(hub.path(), whisper.repository, "abc");
        let mut file = std::fs::File::create(catalog.join(whisper.filename)).unwrap();
        std::io::Write::write_all(&mut file, GGUF_MAGIC).unwrap();
        // Sparse: the pinned size without writing it.
        file.set_len(whisper.bytes).unwrap();
        drop(file);
        std::fs::write(catalog.join("other.gguf"), b"GGUF\x03\0\0\0").unwrap();
        let ggml = snapshot(hub.path(), "ggerganov/whisper.cpp", "def");
        std::fs::create_dir_all(ggml.join("models")).unwrap();
        std::fs::write(ggml.join("models/ggml-small.bin"), b"lmgg\0\0").unwrap();
        std::fs::write(ggml.join("pytorch_model.bin"), b"PK\x03\x04").unwrap();
        std::fs::write(ggml.join("README.md"), b"lmgg").unwrap();
        snapshot(hub.path(), "nobody/empty", "000");
        std::fs::create_dir_all(hub.path().join("datasets--x--y/snapshots/1")).unwrap();

        let found = scan(hub.path());
        let summary: Vec<_> = found
            .iter()
            .map(|model| {
                (
                    model.repository.as_str(),
                    model.file_name.as_str(),
                    model.format,
                    model.model,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    whisper.repository,
                    whisper.filename,
                    CustomSttModelFormat::Gguf,
                    Some(GgufModel::WhisperLargeV3Turbo)
                ),
                (
                    "ggerganov/whisper.cpp",
                    "models/ggml-small.bin",
                    CustomSttModelFormat::Ggml,
                    None
                ),
                (
                    whisper.repository,
                    "other.gguf",
                    CustomSttModelFormat::Gguf,
                    None
                ),
            ]
        );
    }

    #[test]
    fn a_file_that_does_not_match_the_pinned_hash_is_not_imported() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("model.gguf");
        std::fs::write(&source, b"GGUF\x03\0\0\0").unwrap();
        let destination = directory.path().join("models");

        let error = import(&source, GgufModel::WhisperLargeV3Turbo, &destination)
            .unwrap_err()
            .to_string();

        assert!(error.contains("not the one Librelog downloads"), "{error}");
        assert!(!destination.exists());
    }
}
