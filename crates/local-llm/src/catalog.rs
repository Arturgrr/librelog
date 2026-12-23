use std::path::{Path, PathBuf};

/// The chat models Librelog offers to download and run with its built-in
/// llama.cpp server. Each is one GGUF file from its publisher's own
/// Hugging Face repository, pinned by revision, byte size and SHA-256, and
/// used unmodified.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
pub enum LlmModel {
    #[serde(rename = "qwen3-4b")]
    Qwen3_4B,
    #[serde(rename = "qwen3-8b")]
    Qwen3_8B,
    #[serde(rename = "granite-4.0-micro")]
    Granite4Micro,
    #[serde(rename = "ministral-3-8b")]
    Ministral3_8B,
    #[serde(rename = "ministral-3-3b")]
    Ministral3_3B,
    #[serde(rename = "openwhispr-text-edit-0.8b")]
    TextEdit0_8B,
    #[serde(rename = "openwhispr-text-edit-2b")]
    TextEdit2B,
    #[serde(rename = "openwhispr-text-edit-4b")]
    TextEdit4B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlmArtifact {
    pub repository: &'static str,
    pub revision: &'static str,
    pub filename: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

impl LlmArtifact {
    pub fn download_url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repository, self.revision, self.filename
        )
    }

    /// The repository page at the pinned revision.
    pub fn source_url(&self) -> String {
        format!(
            "https://huggingface.co/{}/tree/{}",
            self.repository, self.revision
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct License {
    pub spdx: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub attribution: &'static str,
}

#[derive(Debug)]
pub struct LlmModelInfo {
    pub display_name: &'static str,
    pub artifact: LlmArtifact,
    pub license: License,
    /// The context length the GGUF declares (`<arch>.context_length`).
    pub context_length: u32,
    /// Bytes of f16 KV cache per token: layers x 2 (K and V) x KV heads x
    /// head dimension x 2 bytes, from the GGUF's metadata.
    pub kv_bytes_per_token: u64,
    /// Trained only to clean up dictation, so it is never offered for
    /// summaries or chat, and runs with the smallest context.
    pub cleanup_only: bool,
}

const APACHE_URL: &str = "https://www.apache.org/licenses/LICENSE-2.0";

// Values read from each file at its pinned revision: size and SHA-256 from
// Hugging Face (`x-linked-size`, `x-linked-etag`), context and KV shape from
// the GGUF header (`block_count`, `attention.head_count_kv`,
// `attention.key_length`/`value_length` or embedding / head count), and the
// licence from the repository's README front matter.
static QWEN3_4B: LlmModelInfo = LlmModelInfo {
    display_name: "Qwen3 4B",
    artifact: LlmArtifact {
        repository: "Qwen/Qwen3-4B-GGUF",
        revision: "bc640142c66e1fdd12af0bd68f40445458f3869b",
        filename: "Qwen3-4B-Q4_K_M.gguf",
        bytes: 2_497_280_256,
        sha256: "7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5",
    },
    license: License {
        spdx: "Apache-2.0",
        name: "Apache License 2.0",
        url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF/blob/bc640142c66e1fdd12af0bd68f40445458f3869b/LICENSE",
        attribution: "Qwen3 4B by the Qwen team, Alibaba Cloud, licensed under the Apache \
                      License 2.0. GGUF file published by Qwen.",
    },
    context_length: 40_960,
    // 36 layers x 2 x 8 KV heads x 128.
    kv_bytes_per_token: 36 * 2 * 8 * 128 * 2,
    cleanup_only: false,
};

static QWEN3_8B: LlmModelInfo = LlmModelInfo {
    display_name: "Qwen3 8B",
    artifact: LlmArtifact {
        repository: "Qwen/Qwen3-8B-GGUF",
        revision: "7c41481f57cb95916b40956ab2f0b139b296d974",
        filename: "Qwen3-8B-Q4_K_M.gguf",
        bytes: 5_027_783_488,
        sha256: "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785",
    },
    license: License {
        spdx: "Apache-2.0",
        name: "Apache License 2.0",
        url: "https://huggingface.co/Qwen/Qwen3-8B-GGUF/blob/7c41481f57cb95916b40956ab2f0b139b296d974/LICENSE",
        attribution: "Qwen3 8B by the Qwen team, Alibaba Cloud, licensed under the Apache \
                      License 2.0. GGUF file published by Qwen.",
    },
    context_length: 40_960,
    // 36 layers x 2 x 8 KV heads x 128.
    kv_bytes_per_token: 36 * 2 * 8 * 128 * 2,
    cleanup_only: false,
};

static GRANITE_4_MICRO: LlmModelInfo = LlmModelInfo {
    display_name: "Granite 4.0 Micro",
    artifact: LlmArtifact {
        repository: "ibm-granite/granite-4.0-micro-GGUF",
        revision: "ec48475f0c811d812fbfb61975717a9c36eeb652",
        filename: "granite-4.0-micro-Q4_K_M.gguf",
        bytes: 2_099_502_528,
        sha256: "97c417dcc0534b0737c74016fb2af083cb17c3b51eaac621192d23961b7024eb",
    },
    license: License {
        spdx: "Apache-2.0",
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Granite 4.0 Micro by IBM, licensed under the Apache License 2.0. GGUF \
                      file published by IBM Granite.",
    },
    context_length: 131_072,
    // 40 attention layers x 2 x 8 KV heads x 64 (2560 / 40 heads).
    kv_bytes_per_token: 40 * 2 * 8 * 64 * 2,
    cleanup_only: false,
};

static MINISTRAL_3_8B: LlmModelInfo = LlmModelInfo {
    display_name: "Ministral 3 8B",
    artifact: LlmArtifact {
        repository: "mistralai/Ministral-3-8B-Instruct-2512-GGUF",
        revision: "0102285ad796bd99af90f58de616092e5630e970",
        filename: "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf",
        bytes: 5_198_911_904,
        sha256: "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761",
    },
    license: License {
        spdx: "Apache-2.0",
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Ministral 3 8B Instruct (2512) by Mistral AI, licensed under the Apache \
                      License 2.0. GGUF file published by Mistral AI.",
    },
    context_length: 262_144,
    // 34 layers x 2 x 8 KV heads x 128.
    kv_bytes_per_token: 34 * 2 * 8 * 128 * 2,
    cleanup_only: false,
};

static MINISTRAL_3_3B: LlmModelInfo = LlmModelInfo {
    display_name: "Ministral 3 3B",
    artifact: LlmArtifact {
        repository: "mistralai/Ministral-3-3B-Instruct-2512-GGUF",
        revision: "eb599d408350ea2bb60452cb86be7c7b2fc28227",
        filename: "Ministral-3-3B-Instruct-2512-Q4_K_M.gguf",
        bytes: 2_147_023_008,
        sha256: "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8",
    },
    license: License {
        spdx: "Apache-2.0",
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Ministral 3 3B Instruct (2512) by Mistral AI, licensed under the Apache \
                      License 2.0. GGUF file published by Mistral AI.",
    },
    context_length: 262_144,
    // 26 layers x 2 x 8 KV heads x 128.
    kv_bytes_per_token: 26 * 2 * 8 * 128 * 2,
    cleanup_only: false,
};

// OpenWhispr's dictation cleanup fine-tunes of Qwen 3.5. Pins from
// OpenWhispr's model registry (OpenWhispr/openwhispr at 72ed1b6f,
// `src/models/modelRegistryData.json`, MIT). The KV cache is an upper bound,
// not read from the file: it counts every layer as an attention layer, while
// Qwen 3.5 keeps a KV cache in one layer of four.
const AGPL_3_0: License = License {
    spdx: "AGPL-3.0",
    name: "GNU Affero General Public License v3.0",
    url: "https://www.gnu.org/licenses/agpl-3.0.html",
    attribution: "OpenWhispr Text Edit by OpenWhispr, licensed under the GNU Affero General \
                  Public License v3.0, fine-tuned from Qwen 3.5 by the Qwen team, Alibaba \
                  Cloud. GGUF file published by OpenWhispr.",
};

static TEXT_EDIT_0_8B: LlmModelInfo = LlmModelInfo {
    display_name: "OpenWhispr Text Edit 0.8B",
    artifact: LlmArtifact {
        repository: "OpenWhispr/openwhispr-text-edit-0.8b-GGUF",
        revision: "10d3c105d746f24f3ea7e18b151fef77ef62a39b",
        filename: "openwhispr-text-edit-0.8b-v1-Q8_0.gguf",
        bytes: 811_843_616,
        sha256: "679ae96080489d6f97fd50222d59f9b25a7401973325ae383e700e127ecf989b",
    },
    license: AGPL_3_0,
    context_length: 262_144,
    kv_bytes_per_token: 24 * 2 * 2 * 256 * 2,
    cleanup_only: true,
};

static TEXT_EDIT_2B: LlmModelInfo = LlmModelInfo {
    display_name: "OpenWhispr Text Edit 2B",
    artifact: LlmArtifact {
        repository: "OpenWhispr/openwhispr-text-edit-2b-GGUF",
        revision: "c4bd05d030210d4da0389a15e17e991e0d932c1b",
        filename: "openwhispr-text-edit-2b-v1-Q4_K_M.gguf",
        bytes: 1_274_396_960,
        sha256: "2e5df29a27a68d005b2fc32cc65c879f36b0f3cedf1d38f2e82bc838b6723f98",
    },
    license: AGPL_3_0,
    context_length: 262_144,
    kv_bytes_per_token: 24 * 2 * 2 * 256 * 2,
    cleanup_only: true,
};

static TEXT_EDIT_4B: LlmModelInfo = LlmModelInfo {
    display_name: "OpenWhispr Text Edit 4B",
    artifact: LlmArtifact {
        repository: "OpenWhispr/openwhispr-text-edit-4b-GGUF",
        revision: "eb4ff9bb5187ff4f2b29f2fd26b8d2096a773d80",
        filename: "openwhispr-text-edit-4b-v1-Q4_K_M.gguf",
        bytes: 2_708_804_800,
        sha256: "a277a013b8861eca54726d38bb5bfa81e1f6aebeb8318e0e73cec3e9a66bdc86",
    },
    license: AGPL_3_0,
    context_length: 262_144,
    kv_bytes_per_token: 32 * 2 * 2 * 256 * 2,
    cleanup_only: true,
};

#[derive(Debug)]
pub struct UnknownLlmModel(pub String);

impl std::fmt::Display for UnknownLlmModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown built-in model: {}", self.0)
    }
}

impl std::error::Error for UnknownLlmModel {}

impl std::str::FromStr for LlmModel {
    type Err = UnknownLlmModel;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|model| model.as_str() == value)
            .ok_or_else(|| UnknownLlmModel(value.to_string()))
    }
}

impl std::fmt::Display for LlmModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl LlmModel {
    pub const ALL: &'static [LlmModel] = &[
        LlmModel::Qwen3_4B,
        LlmModel::Qwen3_8B,
        LlmModel::Granite4Micro,
        LlmModel::Ministral3_8B,
        LlmModel::Ministral3_3B,
        LlmModel::TextEdit0_8B,
        LlmModel::TextEdit2B,
        LlmModel::TextEdit4B,
    ];

    /// What onboarding offers and what Settings suggests first.
    pub const DEFAULT: LlmModel = LlmModel::Qwen3_4B;

    pub const fn as_str(self) -> &'static str {
        match self {
            LlmModel::Qwen3_4B => "qwen3-4b",
            LlmModel::Qwen3_8B => "qwen3-8b",
            LlmModel::Granite4Micro => "granite-4.0-micro",
            LlmModel::Ministral3_8B => "ministral-3-8b",
            LlmModel::Ministral3_3B => "ministral-3-3b",
            LlmModel::TextEdit0_8B => "openwhispr-text-edit-0.8b",
            LlmModel::TextEdit2B => "openwhispr-text-edit-2b",
            LlmModel::TextEdit4B => "openwhispr-text-edit-4b",
        }
    }

    pub fn info(self) -> &'static LlmModelInfo {
        match self {
            LlmModel::Qwen3_4B => &QWEN3_4B,
            LlmModel::Qwen3_8B => &QWEN3_8B,
            LlmModel::Granite4Micro => &GRANITE_4_MICRO,
            LlmModel::Ministral3_8B => &MINISTRAL_3_8B,
            LlmModel::Ministral3_3B => &MINISTRAL_3_3B,
            LlmModel::TextEdit0_8B => &TEXT_EDIT_0_8B,
            LlmModel::TextEdit2B => &TEXT_EDIT_2B,
            LlmModel::TextEdit4B => &TEXT_EDIT_4B,
        }
    }

    pub fn artifact(self) -> &'static LlmArtifact {
        &self.info().artifact
    }

    /// The model file's place under the app's models directory.
    pub fn relative_path(self) -> PathBuf {
        Path::new("llm").join(self.artifact().filename)
    }
}

impl anlg_model_downloader::DownloadableModel for LlmModel {
    fn download_key(&self) -> String {
        format!("llm:{}", self.as_str())
    }

    fn download_url(&self) -> Option<String> {
        Some(self.artifact().download_url())
    }

    fn download_sha256(&self) -> Option<String> {
        Some(self.artifact().sha256.to_string())
    }

    fn download_size(&self) -> Option<u64> {
        Some(self.artifact().bytes)
    }

    fn download_destination(&self, models_base: &Path) -> PathBuf {
        models_base.join(self.relative_path())
    }

    fn is_downloaded(&self, models_base: &Path) -> Result<bool, anlg_model_downloader::Error> {
        // A file of the pinned size; the downloader checked its SHA-256
        // before moving it into place.
        Ok(std::fs::metadata(self.download_destination(models_base))
            .is_ok_and(|meta| meta.is_file() && meta.len() == self.artifact().bytes))
    }

    fn finalize_download(
        &self,
        _downloaded_path: &Path,
        _models_base: &Path,
    ) -> Result<(), anlg_model_downloader::Error> {
        Ok(())
    }

    fn delete_downloaded(&self, models_base: &Path) -> Result<(), anlg_model_downloader::Error> {
        anlg_model_downloader::remove_to_trash(&self.download_destination(models_base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The model publishers' own Hugging Face accounts. Files from converters
    // (unsloth, bartowski, ...) were not approved.
    const PUBLISHERS: &[&str] = &["Qwen", "ibm-granite", "mistralai", "OpenWhispr"];

    // A catalog edit that breaks a pin would download an unverified or
    // third-party file.
    #[test]
    fn every_entry_is_pinned_to_its_publishers_repository() {
        let mut ids = std::collections::HashSet::new();
        let mut files = std::collections::HashSet::new();
        for model in LlmModel::ALL.iter().copied() {
            let info = model.info();
            let artifact = info.artifact;
            assert!(ids.insert(model.as_str()), "{model}");
            assert!(files.insert(artifact.filename), "{model}");
            assert_eq!(
                serde_json::to_string(&model).unwrap(),
                format!("\"{}\"", model.as_str())
            );
            assert_eq!(model.as_str().parse::<LlmModel>().unwrap(), model);

            let (owner, _) = artifact.repository.split_once('/').unwrap();
            assert!(PUBLISHERS.contains(&owner), "{model}: {owner}");
            assert!(artifact.repository.ends_with("-GGUF"), "{model}");
            assert_eq!(artifact.revision.len(), 40, "{model}");
            assert!(
                artifact
                    .revision
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{model}"
            );
            assert_eq!(artifact.sha256.len(), 64, "{model}");
            assert!(
                artifact
                    .sha256
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{model}"
            );
            assert!(
                artifact.filename.ends_with("Q4_K_M.gguf")
                    || artifact.filename.ends_with("Q8_0.gguf"),
                "{model}"
            );
            assert!(artifact.bytes > 500_000_000, "{model}");
            assert_eq!(
                artifact.download_url(),
                format!(
                    "https://huggingface.co/{}/resolve/{}/{}",
                    artifact.repository, artifact.revision, artifact.filename
                )
            );
            assert!(info.license.url.starts_with("https://"), "{model}");
            assert!(!info.license.attribution.is_empty(), "{model}");
            assert!(info.context_length >= 32_768, "{model}");
            assert!(info.kv_bytes_per_token > 0, "{model}");
        }
    }
}
