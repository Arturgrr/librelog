//! The transcribe.cpp speech models Librelog offers to download. Each one is a
//! single file pinned by its Hugging Face revision, byte size and SHA-256, and
//! is fetched on request from its publisher; Librelog never redistributes or
//! modifies it.
//!
//! The pins, language lists and language-hint rules come from Hex's catalog
//! (anomalyco/hex at 3dc7f538, `src/transcription/{artifacts,models}.rs`, MIT,
//! Copyright (c) 2026 Christopher Langton), and at 96d8ed31 for KB-Whisper
//! Medium, Granite Speech 5.0 and Parakeet TDT 0.6B v2, and from its `dev`
//! branch (read 2026-12-21) for Orukeet, Underdog Bark 3.0 and QwenCleo-ASR.
//! SenseVoice Small's pin is from Handy's catalog (cjpais/Handy, MIT), and at
//! cbde284e so are those of Cohere Transcribe 2, GigaAM Multilingual and every
//! lighter Q4_K_M file; Fluid Speech Pro's is from Hex's `dev` branch (read
//! 2026-12-23). The other pins were
//! read from each file's Hugging Face repository, and its GGUF header for the
//! architecture and variant. The licences were read from each
//! file's repository at the pinned revision and from the model it converts.

mod catalog;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use catalog::WHISPER_LANGUAGES;

static PREFER_LIGHT: AtomicBool = AtomicBool::new(false);

/// Whether models transcribe on the CPU here, so that downloads take a model's
/// lighter file where it has one. Files already downloaded keep working.
pub fn set_prefer_light(prefer: bool) {
    PREFER_LIGHT.store(prefer, Ordering::Relaxed);
}

pub fn prefer_light() -> bool {
    PREFER_LIGHT.load(Ordering::Relaxed)
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
pub enum GgufModel {
    #[serde(rename = "gguf-whisper-large-v3-turbo")]
    WhisperLargeV3Turbo,
    #[serde(rename = "gguf-parakeet-tdt-0.6b-v3")]
    ParakeetTdtV3,
    #[serde(rename = "gguf-parakeet-ultra")]
    ParakeetUltra,
    #[serde(rename = "gguf-qwen3-asr-0.6b")]
    Qwen3Asr06B,
    #[serde(rename = "gguf-qwen3-asr-1.7b")]
    Qwen3Asr17B,
    #[serde(rename = "gguf-cohere-transcribe")]
    CohereTranscribe,
    #[serde(rename = "gguf-gigaam-v3")]
    GigaAmV3,
    #[serde(rename = "gguf-nb-whisper-medium")]
    NbWhisperMedium,
    #[serde(rename = "gguf-ivrit-whisper-large-v3-turbo")]
    IvritWhisperLargeV3Turbo,
    #[serde(rename = "gguf-nemotron-3.5-asr")]
    Nemotron35Asr,
    #[serde(rename = "gguf-whisper-small")]
    WhisperSmall,
    #[serde(rename = "gguf-whisper-small.en")]
    WhisperSmallEn,
    #[serde(rename = "gguf-whisper-base")]
    WhisperBase,
    #[serde(rename = "gguf-whisper-base.en")]
    WhisperBaseEn,
    #[serde(rename = "gguf-whisper-tiny")]
    WhisperTiny,
    #[serde(rename = "gguf-whisper-tiny.en")]
    WhisperTinyEn,
    #[serde(rename = "gguf-distil-whisper-large-v3-ptbr")]
    DistilWhisperPtBr,
    #[serde(rename = "gguf-kb-whisper-medium")]
    KbWhisperMedium,
    #[serde(rename = "gguf-parakeet-tdt-0.6b-v2")]
    ParakeetTdtV2,
    #[serde(rename = "gguf-granite-speech-5.0")]
    GraniteSpeech5,
    #[serde(rename = "gguf-moonshine-base")]
    MoonshineBase,
    #[serde(rename = "gguf-moonshine-tiny")]
    MoonshineTiny,
    #[serde(rename = "gguf-canary-1b-v2")]
    Canary1bV2,
    #[serde(rename = "gguf-canary-180m-flash")]
    Canary180mFlash,
    #[serde(rename = "gguf-voxtral-mini-3b")]
    VoxtralMini3B,
    #[serde(rename = "gguf-orukeet")]
    Orukeet,
    #[serde(rename = "gguf-underdog-bark-3.0-pro")]
    UnderdogBark3Pro,
    #[serde(rename = "gguf-underdog-bark-3.0-clean")]
    UnderdogBark3Clean,
    #[serde(rename = "gguf-qwencleo-asr-1.7b")]
    QwenCleoAsr,
    #[serde(rename = "gguf-sensevoice-small")]
    SenseVoiceSmall,
    #[serde(rename = "gguf-cohere-transcribe-2")]
    CohereTranscribe2,
    #[serde(rename = "gguf-cohere-transcribe-2-nano")]
    CohereTranscribe2Nano,
    #[serde(rename = "gguf-gigaam-multilingual-v2")]
    GigaAmMultilingual,
    #[serde(rename = "gguf-fluid-speech-pro")]
    FluidSpeechPro,
    // Not in `GgufModel::ALL`, so never offered, until a GGUF of it is
    // published and pinned in the catalog.
    #[serde(rename = "gguf-ribbon-1")]
    Ribbon1,
}

/// One downloadable model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GgufArtifact {
    pub repository: &'static str,
    pub revision: &'static str,
    pub filename: &'static str,
    /// The name Librelog keeps the file under, when another catalog file
    /// has the same name.
    pub stored_as: Option<&'static str>,
    pub bytes: u64,
    pub sha256: &'static str,
    /// What transcribe.cpp reports for the file (`Model::arch`, `Model::variant`).
    pub architecture: &'static str,
    pub variant: &'static str,
}

/// Librelog's own repository. A model published here is a file of the release
/// whose tag is the artifact's `revision`; the others are on Hugging Face.
const MODEL_RELEASES_REPOSITORY: &str = "Arturgrr/librelog";

impl GgufArtifact {
    pub fn stored_filename(&self) -> &'static str {
        self.stored_as.unwrap_or(self.filename)
    }

    /// The file's place under the app's models directory.
    pub fn relative_path(&self) -> PathBuf {
        Path::new("stt").join("gguf").join(self.stored_filename())
    }

    pub fn download_url(&self) -> String {
        if self.repository == MODEL_RELEASES_REPOSITORY {
            return format!(
                "https://github.com/{}/releases/download/{}/{}",
                self.repository, self.revision, self.filename
            );
        }
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repository, self.revision, self.filename
        )
    }

    /// The repository page at the pinned revision.
    pub fn source_url(&self) -> String {
        if self.repository == MODEL_RELEASES_REPOSITORY {
            return format!(
                "https://github.com/{}/releases/tag/{}",
                self.repository, self.revision
            );
        }
        format!(
            "https://huggingface.co/{}/tree/{}",
            self.repository, self.revision
        )
    }
}

/// The licence a model is published under, as shown next to its download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct License {
    /// The SPDX identifier, when the licence has one.
    pub spdx: Option<&'static str>,
    pub name: &'static str,
    /// The licence text.
    pub url: &'static str,
    /// The credit the licence asks for, naming the model, its author and the
    /// file's converter.
    pub attribution: &'static str,
}

/// The finest word timing a model gives.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "lowercase")]
pub enum TimestampGranularity {
    /// Times for each word (token-level alignment).
    Word,
    /// Times for each segment; word times are spread across the segment.
    Segment,
    /// Text only; word times are spread across the speech chunk.
    None,
}

#[derive(Debug)]
pub struct GgufModelInfo {
    pub display_name: &'static str,
    pub description: &'static str,
    pub artifact: GgufArtifact,
    /// BCP-47 primary language codes; `["*"]` for Whisper's ~100 languages.
    pub languages: &'static [&'static str],
    pub detects_language: bool,
    pub accepts_language_hint: bool,
    /// The language a fine-tune always runs with: it lost language detection.
    pub forced_language: Option<&'static str>,
    pub timestamps: TimestampGranularity,
    pub license: License,
    pub recommended_memory_bytes: u64,
}

/// Settings › on-device transcription device (`local_stt_device`).
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    specta::Type,
)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum DevicePreference {
    /// A GPU unless it failed before under its current driver, else the CPU.
    #[default]
    Auto = 0,
    /// The best GPU, even one that failed before.
    Gpu = 1,
    Cpu = 2,
}

/// One device on-device transcription can run on, for Settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct SttDevice {
    /// Stable within a machine and driver: description, backend and hardware id.
    pub id: String,
    pub name: String,
    pub kind: SttDeviceKind,
    /// "cpu", "metal", "vulkan", ...
    pub backend: String,
    /// It failed before under its current driver, so Auto skips it.
    pub failed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SttDeviceKind {
    Gpu,
    Cpu,
}

#[derive(Debug)]
pub struct UnknownGgufModel(pub String);

impl std::fmt::Display for UnknownGgufModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown GGUF model: {}", self.0)
    }
}

impl std::error::Error for UnknownGgufModel {}

impl std::str::FromStr for GgufModel {
    type Err = UnknownGgufModel;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|model| model.as_str() == value)
            .ok_or_else(|| UnknownGgufModel(value.to_string()))
    }
}

impl std::fmt::Display for GgufModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl GgufModel {
    pub const ALL: &'static [GgufModel] = &[
        GgufModel::WhisperLargeV3Turbo,
        GgufModel::ParakeetTdtV3,
        GgufModel::ParakeetUltra,
        GgufModel::Qwen3Asr06B,
        GgufModel::Qwen3Asr17B,
        GgufModel::CohereTranscribe,
        GgufModel::GigaAmV3,
        GgufModel::NbWhisperMedium,
        GgufModel::IvritWhisperLargeV3Turbo,
        GgufModel::Nemotron35Asr,
        GgufModel::WhisperSmall,
        GgufModel::WhisperSmallEn,
        GgufModel::WhisperBase,
        GgufModel::WhisperBaseEn,
        GgufModel::WhisperTiny,
        GgufModel::WhisperTinyEn,
        GgufModel::DistilWhisperPtBr,
        GgufModel::KbWhisperMedium,
        GgufModel::ParakeetTdtV2,
        GgufModel::GraniteSpeech5,
        GgufModel::MoonshineBase,
        GgufModel::MoonshineTiny,
        GgufModel::Canary1bV2,
        GgufModel::Canary180mFlash,
        GgufModel::VoxtralMini3B,
        GgufModel::Orukeet,
        GgufModel::UnderdogBark3Pro,
        GgufModel::UnderdogBark3Clean,
        GgufModel::QwenCleoAsr,
        GgufModel::SenseVoiceSmall,
        GgufModel::CohereTranscribe2,
        GgufModel::CohereTranscribe2Nano,
        GgufModel::GigaAmMultilingual,
        GgufModel::FluidSpeechPro,
        GgufModel::Ribbon1,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            GgufModel::WhisperLargeV3Turbo => "gguf-whisper-large-v3-turbo",
            GgufModel::ParakeetTdtV3 => "gguf-parakeet-tdt-0.6b-v3",
            GgufModel::ParakeetUltra => "gguf-parakeet-ultra",
            GgufModel::Qwen3Asr06B => "gguf-qwen3-asr-0.6b",
            GgufModel::Qwen3Asr17B => "gguf-qwen3-asr-1.7b",
            GgufModel::CohereTranscribe => "gguf-cohere-transcribe",
            GgufModel::GigaAmV3 => "gguf-gigaam-v3",
            GgufModel::NbWhisperMedium => "gguf-nb-whisper-medium",
            GgufModel::IvritWhisperLargeV3Turbo => "gguf-ivrit-whisper-large-v3-turbo",
            GgufModel::Nemotron35Asr => "gguf-nemotron-3.5-asr",
            GgufModel::WhisperSmall => "gguf-whisper-small",
            GgufModel::WhisperSmallEn => "gguf-whisper-small.en",
            GgufModel::WhisperBase => "gguf-whisper-base",
            GgufModel::WhisperBaseEn => "gguf-whisper-base.en",
            GgufModel::WhisperTiny => "gguf-whisper-tiny",
            GgufModel::WhisperTinyEn => "gguf-whisper-tiny.en",
            GgufModel::DistilWhisperPtBr => "gguf-distil-whisper-large-v3-ptbr",
            GgufModel::KbWhisperMedium => "gguf-kb-whisper-medium",
            GgufModel::ParakeetTdtV2 => "gguf-parakeet-tdt-0.6b-v2",
            GgufModel::GraniteSpeech5 => "gguf-granite-speech-5.0",
            GgufModel::MoonshineBase => "gguf-moonshine-base",
            GgufModel::MoonshineTiny => "gguf-moonshine-tiny",
            GgufModel::Canary1bV2 => "gguf-canary-1b-v2",
            GgufModel::Canary180mFlash => "gguf-canary-180m-flash",
            GgufModel::VoxtralMini3B => "gguf-voxtral-mini-3b",
            GgufModel::Orukeet => "gguf-orukeet",
            GgufModel::UnderdogBark3Pro => "gguf-underdog-bark-3.0-pro",
            GgufModel::UnderdogBark3Clean => "gguf-underdog-bark-3.0-clean",
            GgufModel::QwenCleoAsr => "gguf-qwencleo-asr-1.7b",
            GgufModel::SenseVoiceSmall => "gguf-sensevoice-small",
            GgufModel::CohereTranscribe2 => "gguf-cohere-transcribe-2",
            GgufModel::CohereTranscribe2Nano => "gguf-cohere-transcribe-2-nano",
            GgufModel::GigaAmMultilingual => "gguf-gigaam-multilingual-v2",
            GgufModel::FluidSpeechPro => "gguf-fluid-speech-pro",
            GgufModel::Ribbon1 => "gguf-ribbon-1",
        }
    }

    pub fn info(self) -> &'static GgufModelInfo {
        catalog::info(self)
    }

    pub fn artifact(self) -> &'static GgufArtifact {
        &self.info().artifact
    }

    /// The lighter Q4_K_M file, for a model that runs faster on a CPU with it.
    pub fn light_artifact(self) -> Option<&'static GgufArtifact> {
        catalog::light(self)
    }

    /// Every file that is this model: its main one, then the lighter one.
    pub fn artifacts(self) -> impl Iterator<Item = &'static GgufArtifact> {
        std::iter::once(self.artifact()).chain(self.light_artifact())
    }

    /// The file to download on this computer ([`set_prefer_light`]).
    pub fn download_artifact(self) -> &'static GgufArtifact {
        self.light_artifact()
            .filter(|_| prefer_light())
            .unwrap_or_else(|| self.artifact())
    }

    /// Which file of the model is downloaded. With both there, the one a
    /// download would pick now wins.
    pub fn installed_artifact(self, models_base: &Path) -> Option<&'static GgufArtifact> {
        std::iter::once(self.download_artifact())
            .chain(self.artifacts())
            .find(|artifact| models_base.join(artifact.relative_path()).is_file())
    }

    /// The model's downloaded file under the app's models directory.
    pub fn installed_path(self, models_base: &Path) -> Option<PathBuf> {
        self.installed_artifact(models_base)
            .map(|artifact| models_base.join(artifact.relative_path()))
    }

    /// Whether the model transcribes `language` (any BCP-47 tag; only its
    /// primary subtag counts).
    pub fn supports_language(self, language: &str) -> bool {
        let code = primary_subtag(language);
        let info = self.info();
        if info.languages == ["*"] {
            return WHISPER_LANGUAGES.contains(&code.as_str());
        }
        info.languages.contains(&code.as_str())
    }

    /// The language to pass transcribe.cpp for a request in `requested`
    /// (spoken languages, most likely first); `None` lets the model detect
    /// it or use its only language.
    pub fn runtime_language<S: AsRef<str>>(self, requested: &[S]) -> Option<String> {
        let info = self.info();
        if let Some(language) = info.forced_language {
            return Some(language.to_string());
        }
        if !info.accepts_language_hint {
            return None;
        }
        let chosen = requested
            .iter()
            .map(|language| primary_subtag(language.as_ref()))
            .find(|code| self.supports_language(code));
        let chosen = match chosen {
            Some(code) => code,
            None if info.detects_language => return None,
            None if self.supports_language("en") => "en".to_string(),
            None => info.languages.first()?.to_string(),
        };
        Some(self.runtime_code(&chosen))
    }

    fn runtime_code(self, code: &str) -> String {
        match self {
            _ if code == "fil" && self.artifact().architecture == "whisper" => "tl".to_string(),
            // Its prompt takes locales such as `pt-BR`.
            GgufModel::Nemotron35Asr => catalog::NEMOTRON_3_5_LOCALES
                .iter()
                .find_map(|(language, locale)| (*language == code).then_some(*locale))
                .unwrap_or(code)
                .to_string(),
            _ => code.to_string(),
        }
    }

    /// The catalog model a file is, when its name matches a pinned file.
    pub fn from_filename(filename: &str) -> Option<GgufModel> {
        Self::ALL.iter().copied().find(|model| {
            model
                .artifacts()
                .any(|artifact| artifact.stored_filename() == filename)
        })
    }
}

fn primary_subtag(language: &str) -> String {
    let code = language
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    // Norwegian Bokmål goes by Whisper's `no`; `iw` is Hebrew's old code.
    // Settings stores Filipino as ISO 639-1 `tl`, which the catalog lists
    // as `fil`.
    match code.as_str() {
        "nb" => "no".to_string(),
        "iw" => "he".to_string(),
        "tl" => "fil".to_string(),
        _ => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_pinned_licensed_and_serializes_as_its_id() {
        let mut ids = std::collections::HashSet::new();
        let mut files = std::collections::HashSet::new();
        for model in GgufModel::ALL.iter().copied() {
            let info = model.info();
            assert!(ids.insert(model.as_str()), "{model}");
            assert_eq!(
                serde_json::to_string(&model).unwrap(),
                format!("\"{}\"", model.as_str())
            );
            assert_eq!(model.as_str().parse::<GgufModel>().unwrap(), model);
            for artifact in model.artifacts() {
                assert!(files.insert(artifact.stored_filename()), "{model}");
                assert_eq!(
                    GgufModel::from_filename(artifact.stored_filename()),
                    Some(model)
                );
                assert_eq!(artifact.architecture, info.artifact.architecture);
                assert_eq!(artifact.variant, info.artifact.variant);
                assert_eq!(artifact.sha256.len(), 64, "{model}");
                assert!(
                    artifact
                        .sha256
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                    "{model}"
                );
                assert!(artifact.bytes > 0, "{model}");
                if artifact.repository == MODEL_RELEASES_REPOSITORY {
                    assert_eq!(
                        artifact.download_url(),
                        format!(
                            "https://github.com/Arturgrr/librelog/releases/download/{}/{}",
                            artifact.revision, artifact.filename
                        )
                    );
                    continue;
                }
                assert_eq!(artifact.revision.len(), 40, "{model}");
                assert!(
                    artifact.revision.chars().all(|c| c.is_ascii_hexdigit()),
                    "{model}"
                );
                assert!(artifact.download_url().ends_with(&format!(
                    "/resolve/{}/{}",
                    artifact.revision, artifact.filename
                )));
            }
            assert!(!info.license.name.is_empty(), "{model}");
            assert!(info.license.url.starts_with("https://"), "{model}");
            assert!(!info.license.attribution.is_empty(), "{model}");
            assert!(!info.languages.is_empty(), "{model}");
            let languages = info
                .languages
                .iter()
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(languages.len(), info.languages.len(), "{model}");
            if let Some(language) = info.forced_language {
                assert!(model.supports_language(language), "{model}");
            }
        }
    }

    #[test]
    fn language_hints_follow_each_models_input() {
        let cases: &[(GgufModel, &[&str], Option<&str>)] = &[
            (GgufModel::WhisperLargeV3Turbo, &["pt-BR"], Some("pt")),
            (GgufModel::WhisperLargeV3Turbo, &["fil"], Some("tl")),
            (GgufModel::Qwen3Asr06B, &["tl"], Some("fil")),
            (GgufModel::WhisperLargeV3Turbo, &["xx"], None),
            (GgufModel::WhisperLargeV3Turbo, &[], None),
            (GgufModel::ParakeetTdtV3, &["pt"], None),
            (GgufModel::GigaAmV3, &["ru"], None),
            (GgufModel::Nemotron35Asr, &["pt"], Some("pt-BR")),
            (GgufModel::Nemotron35Asr, &["ko", "en"], Some("ko-KR")),
            (GgufModel::Nemotron35Asr, &["he"], None),
            (GgufModel::IvritWhisperLargeV3Turbo, &["en"], Some("he")),
            (GgufModel::NbWhisperMedium, &[], Some("no")),
            (GgufModel::WhisperLargeV3Turbo, &["nb-NO"], Some("no")),
            (GgufModel::CohereTranscribe, &["he", "pt"], Some("pt")),
            (GgufModel::CohereTranscribe, &["he"], Some("en")),
            (GgufModel::Qwen3Asr06B, &["he"], None),
            (GgufModel::WhisperSmall, &["tl"], Some("tl")),
            // Only large-v3 knows Cantonese; the smaller ones would refuse it.
            (GgufModel::WhisperSmall, &["yue"], None),
            (GgufModel::WhisperTinyEn, &["pt"], Some("en")),
            (GgufModel::DistilWhisperPtBr, &["en"], Some("pt")),
            (GgufModel::KbWhisperMedium, &[], Some("sv")),
            (GgufModel::Canary1bV2, &["pt-BR"], Some("pt")),
            (GgufModel::Canary180mFlash, &["ja"], Some("en")),
            (GgufModel::MoonshineTiny, &["en"], None),
            (GgufModel::VoxtralMini3B, &["ja", "pt"], Some("pt")),
            (GgufModel::VoxtralMini3B, &["ja"], None),
            (GgufModel::Orukeet, &["pt"], None),
            (GgufModel::UnderdogBark3Pro, &["en"], None),
            (GgufModel::QwenCleoAsr, &["en"], Some("ar")),
            (GgufModel::SenseVoiceSmall, &["yue", "en"], Some("yue")),
            (GgufModel::SenseVoiceSmall, &["pt"], None),
            (GgufModel::CohereTranscribe2, &["pt-BR"], Some("pt")),
            // Unlike the first Cohere model, it detects the language.
            (GgufModel::CohereTranscribe2Nano, &["he"], None),
            (GgufModel::GigaAmMultilingual, &["kk"], Some("kk")),
            (GgufModel::FluidSpeechPro, &["pt"], None),
        ];
        for (model, requested, expected) in cases {
            assert_eq!(
                model.runtime_language(requested).as_deref(),
                *expected,
                "{model} {requested:?}"
            );
        }
    }
}
