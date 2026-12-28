use crate::{
    GgufArtifact, GgufModel, GgufModelInfo, License, MODEL_RELEASES_REPOSITORY,
    TimestampGranularity,
};

const GIB: u64 = 1024 * 1024 * 1024;

const PARAKEET_V3_LANGUAGES: &[&str] = &[
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt",
    "pl", "pt", "ro", "ru", "sk", "sl", "es", "sv", "uk",
];
const QWEN_LANGUAGES: &[&str] = &[
    "zh", "en", "yue", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi", "ja",
    "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "fil", "fa", "el", "ro", "hu", "mk",
];
const COHERE_LANGUAGES: &[&str] = &[
    "en", "fr", "de", "es", "it", "pt", "nl", "pl", "el", "ar", "ja", "zh", "vi", "ko",
];
const NEMOTRON_3_5_LANGUAGES: &[&str] = &[
    "en", "es", "fr", "de", "it", "pt", "nl", "tr", "ru", "uk", "pl", "cs", "sk", "bg", "hr", "ro",
    "hu", "sv", "da", "fi", "et", "ar", "hi", "ja", "ko", "zh", "vi",
];

/// Nemotron 3.5's language prompt takes these locales.
pub(crate) const NEMOTRON_3_5_LOCALES: &[(&str, &str)] = &[
    ("en", "en-US"),
    ("es", "es-ES"),
    ("fr", "fr-FR"),
    ("de", "de-DE"),
    ("it", "it-IT"),
    ("pt", "pt-BR"),
    ("nl", "nl-NL"),
    ("tr", "tr-TR"),
    ("ru", "ru-RU"),
    ("uk", "uk-UA"),
    ("pl", "pl-PL"),
    ("cs", "cs-CZ"),
    ("sk", "sk-SK"),
    ("bg", "bg-BG"),
    ("hr", "hr-HR"),
    ("ro", "ro-RO"),
    ("hu", "hu-HU"),
    ("sv", "sv-SE"),
    ("da", "da-DK"),
    ("fi", "fi-FI"),
    ("et", "et-EE"),
    ("ar", "ar-AR"),
    ("hi", "hi-IN"),
    ("ja", "ja-JP"),
    ("ko", "ko-KR"),
    ("zh", "zh-CN"),
    ("vi", "vi-VN"),
];

/// Whisper large-v3's language codes, for the `"*"` entry.
pub const WHISPER_LANGUAGES: &[&str] = &[
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it",
    "id", "hi", "fi", "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur",
    "hr", "bg", "lt", "la", "mi", "ml", "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn",
    "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa", "si",
    "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo",
    "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
    "ha", "ba", "jw", "su", "yue", "fil",
];

/// The languages of Whisper before large-v3, which added Cantonese.
const WHISPER_V2_LANGUAGES: &[&str] = &[
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it",
    "id", "hi", "fi", "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur",
    "hr", "bg", "lt", "la", "mi", "ml", "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn",
    "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa", "si",
    "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo",
    "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
    "ha", "ba", "jw", "su", "fil",
];
const CANARY_180M_LANGUAGES: &[&str] = &["en", "de", "es", "fr"];
const CANARY_1B_V2_LANGUAGES: &[&str] = &[
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt",
    "pl", "pt", "ro", "sk", "sl", "es", "sv", "ru", "uk",
];
const VOXTRAL_LANGUAGES: &[&str] = &["en", "fr", "de", "es", "it", "pt", "nl", "hi"];
const GRANITE_SPEECH_5_LANGUAGES: &[&str] = &["en", "fr", "de", "es", "pt", "it", "ja"];

const GIGAAM_MULTILINGUAL_LANGUAGES: &[&str] = &[
    "ru", "en", "kk", "ky", "uz", "be", "fr", "es", "ba", "ka", "hy", "ro", "tk", "az", "tg", "de",
    "it", "nl", "pl", "pt", "tt",
];

const MIT_URL: &str = "https://opensource.org/license/mit";
const APACHE_URL: &str = "https://www.apache.org/licenses/LICENSE-2.0";
const CC_BY_4_URL: &str = "https://creativecommons.org/licenses/by/4.0/legalcode";
const CC_BY_SA_4_URL: &str = "https://creativecommons.org/licenses/by-sa/4.0/legalcode";
const FUNASR_MODEL_LICENSE_URL: &str =
    "https://github.com/modelscope/FunASR/blob/main/MODEL_LICENSE";

static WHISPER_LARGE_V3_TURBO: GgufModelInfo = GgufModelInfo {
    display_name: "Whisper large-v3-turbo",
    description: "OpenAI's multilingual model: about 100 languages with language detection.",
    artifact: GgufArtifact {
        repository: "handy-computer/whisper-large-v3-turbo-gguf",
        revision: "d222c9f621c1128299248f2ded4d8a1820519780",
        filename: "whisper-large-v3-turbo-Q8_0.gguf",
        stored_as: None,
        bytes: 886_381_824,
        sha256: "d5e65f2b0828802ae2c231673d31982cebe3a778c95d9494a9f3efee6bd17448",
        architecture: "whisper",
        variant: "whisper-large-v3-turbo",
    },
    languages: &["*"],
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::Segment,
    // openai/whisper-large-v3-turbo at 41f01f3, the commit converted, is MIT.
    // The GGUF card reads Apache-2.0 "inherited from the base model".
    license: License {
        spdx: Some("MIT"),
        name: "MIT License",
        url: MIT_URL,
        attribution: "Whisper large-v3-turbo by OpenAI, MIT License. GGUF conversion and \
                      Q8_0 quantization by handy-computer for transcribe.cpp.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static PARAKEET_TDT_V3: GgufModelInfo = GgufModelInfo {
    display_name: "Parakeet TDT 0.6B v3",
    description: "NVIDIA's fast model for 25 European languages, with word timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/parakeet-tdt-0.6b-v3-gguf",
        revision: "85ac09ea12fc4b1112fa76810059364bc6adc9de",
        filename: "parakeet-tdt-0.6b-v3-Q8_0.gguf",
        stored_as: None,
        bytes: 739_508_576,
        sha256: "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7",
        architecture: "parakeet",
        variant: "tdt-0.6b-v3",
    },
    languages: PARAKEET_V3_LANGUAGES,
    // It finds the language in the audio and has no language input.
    detects_language: true,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: CC_BY_4_URL,
        attribution: "Parakeet TDT 0.6B v3 by NVIDIA, licensed under CC BY 4.0. Converted to \
                      GGUF and quantized to Q8_0 by handy-computer; the weights were not \
                      retrained.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static PARAKEET_ULTRA: GgufModelInfo = GgufModelInfo {
    display_name: "Parakeet Ultra",
    description: "Moondream's post-trained Parakeet v3 for 25 European languages, with word \
                  timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/parakeet-ultra-gguf",
        revision: "a1539be1b849ea7463b88343e5277b373d0c4ea9",
        filename: "parakeet-ultra-Q8_0.gguf",
        stored_as: None,
        bytes: 740_363_168,
        sha256: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
        architecture: "parakeet",
        variant: "tdt-0.6b-ultra",
    },
    languages: PARAKEET_V3_LANGUAGES,
    detects_language: true,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: "https://huggingface.co/handy-computer/parakeet-ultra-gguf/blob/a1539be1b849ea7463b88343e5277b373d0c4ea9/LICENSE",
        attribution: "Parakeet Ultra by Moondream, based on NVIDIA Parakeet TDT 0.6B v3. GGUF \
                      conversion and quantization by handy-computer. Creative Commons \
                      Attribution 4.0 International (CC BY 4.0).",
    },
    recommended_memory_bytes: 8 * GIB,
};

static QWEN3_ASR_0_6B: GgufModelInfo = GgufModelInfo {
    display_name: "Qwen3-ASR 0.6B",
    description: "Alibaba's model for 30 languages, strong on Asian languages and mixed \
                  speech. No timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/Qwen3-ASR-0.6B-gguf",
        revision: "e4e16599b900eb0cb36e524514756bb92eb092b7",
        filename: "Qwen3-ASR-0.6B-Q8_0.gguf",
        stored_as: None,
        bytes: 850_423_456,
        sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
        architecture: "qwen3_asr",
        variant: "qwen3-asr-0.6b",
    },
    languages: QWEN_LANGUAGES,
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Qwen3-ASR 0.6B by the Qwen team, Alibaba Cloud, licensed under the \
                      Apache License 2.0. GGUF conversion by handy-computer.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static QWEN3_ASR_1_7B: GgufModelInfo = GgufModelInfo {
    display_name: "Qwen3-ASR 1.7B",
    description: "Alibaba's more accurate model for 30 languages, strong on Asian languages \
                  and mixed speech. Large download; no timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/Qwen3-ASR-1.7B-gguf",
        revision: "0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f",
        filename: "Qwen3-ASR-1.7B-Q8_0.gguf",
        stored_as: None,
        bytes: 2_185_030_624,
        sha256: "9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7",
        architecture: "qwen3_asr",
        variant: "qwen3-asr-1.7b",
    },
    languages: QWEN_LANGUAGES,
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Qwen3-ASR 1.7B by the Qwen team, Alibaba Cloud, licensed under the \
                      Apache License 2.0. GGUF conversion by handy-computer.",
    },
    recommended_memory_bytes: 16 * GIB,
};

static COHERE_TRANSCRIBE: GgufModelInfo = GgufModelInfo {
    display_name: "Cohere Transcribe",
    description: "Cohere Labs' most accurate model for 14 languages. Large download; no \
                  timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/cohere-transcribe-03-2026-gguf",
        revision: "dfa4adebb64f3076b7b6b90b721275cc069cb421",
        filename: "cohere-transcribe-03-2026-Q8_0.gguf",
        stored_as: None,
        bytes: 2_410_655_232,
        sha256: "931916663432fd895423a4291a8400221802b288967ca2d435fc5e3141c9e71e",
        architecture: "cohere_asr",
        variant: "cohere-transcribe-03-2026",
    },
    languages: COHERE_LANGUAGES,
    detects_language: false,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Cohere Transcribe (03-2026) by Cohere Labs, licensed under the Apache \
                      License 2.0. GGUF conversion by handy-computer.",
    },
    recommended_memory_bytes: 16 * GIB,
};

static GIGAAM_V3: GgufModelInfo = GgufModelInfo {
    display_name: "GigaAM v3",
    description: "A small, accurate Russian model with punctuation and word timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/gigaam-v3-e2e-rnnt-gguf",
        revision: "3efd5b39882ceadca5570a8fb9fa1a2c801d6d6d",
        filename: "gigaam-v3-e2e-rnnt-Q8_0.gguf",
        stored_as: None,
        bytes: 273_724_832,
        sha256: "78d63b47723b7f8d78c6113a6ef983b5a86e2a86f6c273e1f5cb6967b1c4467a",
        architecture: "gigaam",
        variant: "gigaam-v3-e2e-rnnt",
    },
    languages: &["ru"],
    detects_language: false,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("MIT"),
        name: "MIT License",
        url: "https://huggingface.co/handy-computer/gigaam-v3-e2e-rnnt-gguf/blob/3efd5b39882ceadca5570a8fb9fa1a2c801d6d6d/LICENSE",
        attribution: "GigaAM v3 (e2e RNN-T) by the GigaChat Team, MIT License, Copyright (c) \
                      2024 GigaChat Team. GGUF conversion by handy-computer.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static NB_WHISPER_MEDIUM: GgufModelInfo = GgufModelInfo {
    display_name: "NB-Whisper Medium",
    description: "The National Library of Norway's Whisper for Norwegian.",
    artifact: GgufArtifact {
        repository: "NbAiLab/nb-whisper-medium",
        revision: "0ed074d5985bd56ca4140159a9dbffbc3fb5117e",
        filename: "ggml-model-q5_0.bin",
        stored_as: None,
        bytes: 539_212_484,
        sha256: "18733de634af639a43b0f8c5f5a2ea0920de4c5b32a5570ec130981581c0e5e7",
        architecture: "whisper",
        // transcribe.cpp names a whisper.cpp file by its geometry.
        variant: "whisper-medium",
    },
    languages: &["no"],
    detects_language: false,
    accepts_language_hint: true,
    forced_language: Some("no"),
    timestamps: TimestampGranularity::Segment,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "NB-Whisper Medium by the National Library of Norway, licensed under the \
                      Apache License 2.0, fine-tuned from OpenAI Whisper medium (MIT). \
                      whisper.cpp file published by NbAiLab.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static IVRIT_WHISPER_LARGE_V3_TURBO: GgufModelInfo = GgufModelInfo {
    display_name: "ivrit.ai Whisper large-v3-turbo",
    description: "ivrit.ai's Whisper fine-tune for Hebrew.",
    artifact: GgufArtifact {
        repository: "adolan/ivrit-whisper-large-v3-turbo-gguf",
        revision: "a12befaff80add995ac6a8fe10cbb7f38438c7b5",
        filename: "ivrit-whisper-large-v3-turbo-Q8_0.gguf",
        stored_as: None,
        bytes: 886_381_536,
        sha256: "23756afa3d3c52cd3cb55e259c8373373eba6d19c3858a67531ba2772b7f272f",
        architecture: "whisper",
        variant: "ivrit-whisper-large-v3-turbo",
    },
    languages: &["he"],
    // The fine-tune lost language detection, so it always gets Hebrew.
    detects_language: false,
    accepts_language_hint: true,
    forced_language: Some("he"),
    timestamps: TimestampGranularity::Segment,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "ivrit.ai Whisper large-v3-turbo by ivrit.ai, licensed under the Apache \
                      License 2.0, fine-tuned from OpenAI Whisper large-v3-turbo (MIT). GGUF \
                      conversion by adolan.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static NEMOTRON_3_5_ASR: GgufModelInfo = GgufModelInfo {
    display_name: "Nemotron 3.5 ASR",
    description: "NVIDIA's model for 27 languages, with word timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf",
        revision: "53ce288f69326b415aeef030cfcb02a08a8096dd",
        filename: "nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf",
        stored_as: None,
        bytes: 751_094_240,
        sha256: "b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c",
        architecture: "parakeet",
        variant: "nemotron-3.5-asr-streaming-0.6b",
    },
    languages: NEMOTRON_3_5_LANGUAGES,
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        // Not on the SPDX list.
        spdx: None,
        name: "OpenMDW License Agreement 1.1",
        url: "https://huggingface.co/handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf/blob/53ce288f69326b415aeef030cfcb02a08a8096dd/LICENSE",
        attribution: "Nemotron 3.5 ASR Streaming 0.6B by NVIDIA, licensed under OpenMDW-1.1. \
                      Converted to GGUF and quantized to Q8_0 by handy-computer; the weights \
                      were not retrained.",
    },
    recommended_memory_bytes: 8 * GIB,
};

/// OpenAI's Whisper checkpoints before large-v3, which OpenAI publishes on
/// Hugging Face under Apache-2.0, as handy-computer's Q8_0 GGUF files.
#[allow(clippy::too_many_arguments)]
const fn openai_whisper(
    display_name: &'static str,
    description: &'static str,
    repository: &'static str,
    revision: &'static str,
    filename: &'static str,
    bytes: u64,
    sha256: &'static str,
    variant: &'static str,
    languages: &'static [&'static str],
    attribution: &'static str,
    recommended_memory_bytes: u64,
) -> GgufModelInfo {
    GgufModelInfo {
        display_name,
        description,
        artifact: GgufArtifact {
            repository,
            revision,
            filename,
            stored_as: None,
            bytes,
            sha256,
            architecture: "whisper",
            variant,
        },
        languages,
        // The English-only checkpoints have no language token.
        detects_language: languages.len() > 1,
        accepts_language_hint: true,
        forced_language: None,
        timestamps: TimestampGranularity::Segment,
        license: License {
            spdx: Some("Apache-2.0"),
            name: "Apache License 2.0",
            url: APACHE_URL,
            attribution,
        },
        recommended_memory_bytes,
    }
}

static WHISPER_SMALL: GgufModelInfo = openai_whisper(
    "Whisper small",
    "A mid-sized Whisper for about 100 languages with language detection.",
    "handy-computer/whisper-small-gguf",
    "4afdc7942ecf1997f359deae48a63506b062eac4",
    "whisper-small-Q8_0.gguf",
    269_751_136,
    "9b9c8811bbcc82a7766f0fb0925614bdacb0923b2cc630daeac17108b655b860",
    "whisper-small",
    WHISPER_V2_LANGUAGES,
    "Whisper small by OpenAI, licensed under the Apache License 2.0. Converted to GGUF and \
     quantized to Q8_0 by handy-computer; the weights were not retrained.",
    4 * GIB,
);

static WHISPER_SMALL_EN: GgufModelInfo = openai_whisper(
    "Whisper small (English)",
    "A mid-sized Whisper for English only.",
    "handy-computer/whisper-small.en-gguf",
    "ab86448a84fcc15a96a9a2216d93a8dac8427da3",
    "whisper-small.en-Q8_0.gguf",
    269_674_144,
    "9614e6b7fda2d26018e4f268aece8ca25a83296ea0b534169a585b740bfd71ef",
    "whisper-small.en",
    &["en"],
    "Whisper small.en by OpenAI, licensed under the Apache License 2.0. Converted to GGUF and \
     quantized to Q8_0 by handy-computer; the weights were not retrained.",
    4 * GIB,
);

static WHISPER_BASE: GgufModelInfo = openai_whisper(
    "Whisper base",
    "A small, quick Whisper for about 100 languages with language detection; less accurate \
     than the larger ones.",
    "handy-computer/whisper-base-gguf",
    "42fcd2077de47c36d779309e0e91b76ec620f56d",
    "whisper-base-Q8_0.gguf",
    84_962_880,
    "81c069428bc8a24551a8169cf31cf09bcfd9d4cf50389ae281323c9aa9648c81",
    "whisper-base",
    WHISPER_V2_LANGUAGES,
    "Whisper base by OpenAI, licensed under the Apache License 2.0. Converted to GGUF and \
     quantized to Q8_0 by handy-computer; the weights were not retrained.",
    2 * GIB,
);

static WHISPER_BASE_EN: GgufModelInfo = openai_whisper(
    "Whisper base (English)",
    "A small, quick Whisper for English only; less accurate than the larger ones.",
    "handy-computer/whisper-base.en-gguf",
    "0dd374130837de419035c77d76440aad61ca135c",
    "whisper-base.en-Q8_0.gguf",
    84_886_208,
    "3b46ca40bccbf7609c68d88a36d96077a04ca7c87f2060ede06f129fac3e7652",
    "whisper-base.en",
    &["en"],
    "Whisper base.en by OpenAI, licensed under the Apache License 2.0. Converted to GGUF and \
     quantized to Q8_0 by handy-computer; the weights were not retrained.",
    2 * GIB,
);

static WHISPER_TINY: GgufModelInfo = openai_whisper(
    "Whisper tiny",
    "The smallest Whisper, for about 100 languages: very fast on any computer, but the least \
     accurate.",
    "handy-computer/whisper-tiny-gguf",
    "1bd61cda36bbd22c88fc5a33842498a6e1d30f45",
    "whisper-tiny-Q8_0.gguf",
    45_981_088,
    "325b9c7997cd1eff81ef709d55766565e71be696130cc3a3d444713798706834",
    "whisper-tiny",
    WHISPER_V2_LANGUAGES,
    "Whisper tiny by OpenAI, licensed under the Apache License 2.0. Converted to GGUF and \
     quantized to Q8_0 by handy-computer; the weights were not retrained.",
    2 * GIB,
);

static WHISPER_TINY_EN: GgufModelInfo = openai_whisper(
    "Whisper tiny (English)",
    "The smallest Whisper, for English only: very fast on any computer, but the least accurate.",
    "handy-computer/whisper-tiny.en-gguf",
    "9dd46e00ef0577e354e658c07b3ac5580e9cd211",
    "whisper-tiny.en-Q8_0.gguf",
    45_904_544,
    "e8c9b73c06344307d8b346e07fbe93dd88d894627854bcff31523f1ce44394fa",
    "whisper-tiny.en",
    &["en"],
    "Whisper tiny.en by OpenAI, licensed under the Apache License 2.0. Converted to GGUF and \
     quantized to Q8_0 by handy-computer; the weights were not retrained.",
    2 * GIB,
);

static DISTIL_WHISPER_PT_BR: GgufModelInfo = GgufModelInfo {
    display_name: "Distil-Whisper large-v3 PT-BR",
    description: "A distilled Whisper large-v3 fine-tuned for Brazilian Portuguese.",
    artifact: GgufArtifact {
        repository: "JoaoZaokk/distil-whisper-large-v3-ptbr-ggml",
        revision: "01358344abab7bca6dcca9bc6bc2bf0b19cf4d93",
        filename: "ggml-distil-whisper-large-v3-ptbr-q5_0.bin",
        stored_as: None,
        bytes: 537_819_875,
        sha256: "48be4c4f134d323f5cf10171e10ca0729a93613bcb3fba8dd36cf68e5a843a81",
        architecture: "whisper",
        // transcribe.cpp names a whisper.cpp file by its encoder's geometry.
        variant: "whisper-large-v3",
    },
    languages: &["pt"],
    detects_language: false,
    accepts_language_hint: true,
    forced_language: Some("pt"),
    timestamps: TimestampGranularity::Segment,
    license: License {
        spdx: Some("MIT"),
        name: "MIT License",
        url: MIT_URL,
        attribution: "distil-whisper-large-v3-ptbr by freds0, MIT License, fine-tuned from \
                      Distil-Whisper large-v3 (MIT). whisper.cpp conversion and Q5_0 \
                      quantization by JoaoZaokk.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static KB_WHISPER_MEDIUM: GgufModelInfo = GgufModelInfo {
    display_name: "KB-Whisper Medium",
    description: "The National Library of Sweden's Whisper for Swedish.",
    artifact: GgufArtifact {
        repository: "KBLab/kb-whisper-medium",
        revision: "0abe10b9d7f75d0902656e5c06c5c4d549604dc5",
        filename: "ggml-model-q5_0.bin",
        // NB-Whisper Medium's file has the same name.
        stored_as: Some("kb-whisper-medium-q5_0.bin"),
        bytes: 539_212_484,
        sha256: "7f8762e0ade9e0073674c0d5acae942a0b1ea98add9baa008ee89c94eaba43d0",
        architecture: "whisper",
        variant: "whisper-medium",
    },
    languages: &["sv"],
    detects_language: false,
    accepts_language_hint: true,
    forced_language: Some("sv"),
    timestamps: TimestampGranularity::Segment,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "KB-Whisper Medium by the National Library of Sweden (KBLab), licensed \
                      under the Apache License 2.0, fine-tuned from OpenAI Whisper medium. \
                      whisper.cpp file published by KBLab.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static PARAKEET_TDT_V2: GgufModelInfo = GgufModelInfo {
    display_name: "Parakeet TDT 0.6B v2",
    description: "NVIDIA's fast English model, with punctuation and word timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/parakeet-tdt-0.6b-v2-gguf",
        revision: "58239cf6d0ecb0af921e7936c1e5e0a8dba91dbb",
        filename: "parakeet-tdt-0.6b-v2-Q8_0.gguf",
        stored_as: None,
        bytes: 729_574_912,
        sha256: "f0d0e99cebb6d3b83f1f7069b82b5d3c2e39a54545b0da039cb4bafd9c4e5caa",
        architecture: "parakeet",
        variant: "tdt-0.6b-v2",
    },
    languages: &["en"],
    detects_language: false,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: CC_BY_4_URL,
        attribution: "Parakeet TDT 0.6B v2 by NVIDIA, licensed under CC BY 4.0. Converted to \
                      GGUF and quantized to Q8_0 by handy-computer; the weights were not \
                      retrained.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static GRANITE_SPEECH_5: GgufModelInfo = GgufModelInfo {
    display_name: "Granite Speech 5.0",
    description: "IBM's fast model for 7 languages, with punctuation. No timestamps.",
    artifact: GgufArtifact {
        repository: "17slever17/granite-speech-5.0-470m-turboctc-multilingual-GGUF",
        revision: "62f64d9d5ad35989b06caf199cafe7155944a22b",
        filename: "granite-speech-5.0-470m-turboctc-multilingual-Q8_0.gguf",
        stored_as: None,
        bytes: 505_663_136,
        sha256: "f3efdc05b85b3a764bb5bb7022e69f61cafcecc11605c881c6396a6ed07ec91b",
        architecture: "granite_speech5_ctc",
        variant: "granite-speech-5.0-470m-turboctc",
    },
    languages: GRANITE_SPEECH_5_LANGUAGES,
    // A CTC model with no language input: it transcribes whichever of its
    // languages it hears.
    detects_language: true,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Granite Speech 5.0 470M TurboCTC by IBM, licensed under the Apache \
                      License 2.0. GGUF conversion and Q8_0 quantization by 17slever17; not \
                      an official IBM release.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static MOONSHINE_BASE: GgufModelInfo = GgufModelInfo {
    display_name: "Moonshine Base",
    description: "Useful Sensors' small, fast English model for dictation on modest \
                  computers. No timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/moonshine-base-gguf",
        revision: "124f8cf8d3c1c56ad0f6ebc44aaafc0622e62d97",
        filename: "moonshine-base-Q8_0.gguf",
        stored_as: None,
        bytes: 77_476_480,
        sha256: "7f0027dfd857d310b63a85ef57cadf183da712cc374f85a648f8bc18aaa2efc8",
        architecture: "moonshine",
        variant: "moonshine-base",
    },
    languages: &["en"],
    detects_language: false,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("MIT"),
        name: "MIT License",
        url: MIT_URL,
        attribution: "Moonshine Base by Useful Sensors, MIT License. Converted to GGUF and \
                      quantized to Q8_0 by handy-computer; the weights were not retrained.",
    },
    recommended_memory_bytes: 2 * GIB,
};

static MOONSHINE_TINY: GgufModelInfo = GgufModelInfo {
    display_name: "Moonshine Tiny",
    description: "Useful Sensors' tiny English model: the smallest download, for short \
                  dictation. No timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/moonshine-tiny-gguf",
        revision: "c71a93b8f1cb2b7f7336f31bb54bc96960c16f41",
        filename: "moonshine-tiny-Q8_0.gguf",
        stored_as: None,
        bytes: 35_466_912,
        sha256: "2fd348d7b38f97d309cc3ec6848f3f57f537b80244950f07d2637e463f95a3a1",
        architecture: "moonshine",
        variant: "moonshine-tiny",
    },
    languages: &["en"],
    detects_language: false,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("MIT"),
        name: "MIT License",
        url: MIT_URL,
        attribution: "Moonshine Tiny by Useful Sensors, MIT License. Converted to GGUF and \
                      quantized to Q8_0 by handy-computer; the weights were not retrained.",
    },
    recommended_memory_bytes: 2 * GIB,
};

static CANARY_1B_V2: GgufModelInfo = GgufModelInfo {
    display_name: "Canary 1B v2",
    description: "NVIDIA's model for 25 European languages, with punctuation. No timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/canary-1b-v2-gguf",
        revision: "692af661b140183b60e44f55ad03c59e1e77d078",
        filename: "canary-1b-v2-Q8_0.gguf",
        stored_as: None,
        bytes: 1_144_290_016,
        sha256: "224f83d1bc487b3303b495a7d6874912fdece93de19d1a04b550829c30a5d289",
        architecture: "canary",
        variant: "canary-1b-v2",
    },
    languages: CANARY_1B_V2_LANGUAGES,
    // It transcribes the language it is told, English when none.
    detects_language: false,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: CC_BY_4_URL,
        attribution: "Canary 1B v2 by NVIDIA, licensed under CC BY 4.0. Converted to GGUF and \
                      quantized to Q8_0 by handy-computer; the weights were not retrained.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static CANARY_180M_FLASH: GgufModelInfo = GgufModelInfo {
    display_name: "Canary 180M Flash",
    description: "NVIDIA's small, fast model for English, German, Spanish and French. No \
                  timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/canary-180m-flash-gguf",
        revision: "8b01fc77ac169a0a05c5c0332bbfe54acf65c26f",
        filename: "canary-180m-flash-Q8_0.gguf",
        stored_as: None,
        bytes: 218_447_648,
        sha256: "f942ab746040b531a29ab78ca3afc8dc9564efd8e4c942b5541e53644be9c408",
        architecture: "canary",
        variant: "canary-180m-flash",
    },
    languages: CANARY_180M_LANGUAGES,
    detects_language: false,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: CC_BY_4_URL,
        attribution: "Canary 180M Flash by NVIDIA, licensed under CC BY 4.0. Converted to GGUF \
                      and quantized to Q8_0 by handy-computer; the weights were not retrained.",
    },
    recommended_memory_bytes: 4 * GIB,
};

static VOXTRAL_MINI_3B: GgufModelInfo = GgufModelInfo {
    display_name: "Voxtral Mini 3B",
    description: "Mistral AI's speech model for 8 languages with language detection. Large \
                  download; no timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/Voxtral-Mini-3B-2507-gguf",
        revision: "3d4e8e74a2ada47b400b2957575b2a9c058efe80",
        filename: "Voxtral-Mini-3B-2507-Q8_0.gguf",
        stored_as: None,
        bytes: 5_000_084_128,
        sha256: "06b4dd04e32953ccab0d417125bdd728ec031431596ed5e80123c3c66f29ddc2",
        architecture: "voxtral",
        variant: "voxtral-mini-3b-2507",
    },
    languages: VOXTRAL_LANGUAGES,
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Voxtral Mini 3B (2507) by Mistral AI, licensed under the Apache License \
                      2.0. Converted to GGUF and quantized to Q8_0 by handy-computer; the \
                      weights were not retrained.",
    },
    recommended_memory_bytes: 16 * GIB,
};

static ORUKEET: GgufModelInfo = GgufModelInfo {
    display_name: "Orukeet",
    description: "Oruk AI's tuned Parakeet v3 for 25 European languages, a little more \
                  accurate than v3, with word timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/orukeet-gguf",
        revision: "c5511a3850fce1cbbfa5d94ef815966e1d99275f",
        filename: "orukeet-Q8_0.gguf",
        stored_as: None,
        bytes: 739_508_704,
        sha256: "68cd64b2a6c3c747f0a9f109884ed75b277c266c0fb8e5888c5a9f4d824fb9f7",
        architecture: "parakeet",
        variant: "tdt-0.6b-orukeet",
    },
    languages: PARAKEET_V3_LANGUAGES,
    // Like v3, its base: it finds the language in the audio and has no
    // language input.
    detects_language: true,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("CC-BY-SA-4.0"),
        name: "Creative Commons Attribution-ShareAlike 4.0 International",
        url: CC_BY_SA_4_URL,
        attribution: "Orukeet by Oruk AI, a fine-tune of NVIDIA Parakeet TDT 0.6B v3, licensed \
                      under CC BY-SA 4.0. Converted to GGUF and quantized to Q8_0 by \
                      handy-computer.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static UNDERDOG_BARK_3_PRO: GgufModelInfo = GgufModelInfo {
    display_name: "Underdog Bark 3.0 Pro",
    description: "Conway Research's English Parakeet v3 fine-tune, with word timestamps.",
    artifact: GgufArtifact {
        repository: "joshthomasdev/underdog-bark-3.0-pro-gguf",
        revision: "5c10586263806666c0a8b4905a3346a7c679803e",
        filename: "underdog-bark-3.0-pro-Q8_0.gguf",
        stored_as: None,
        bytes: 739_508_480,
        sha256: "472d151cc1546bd30629c4c25df3a8e555e8990845843ddafe76800c640e9865",
        architecture: "parakeet",
        variant: "tdt-0.6b-bark-3.0-pro",
    },
    languages: &["en"],
    detects_language: false,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: CC_BY_4_URL,
        attribution: "Underdog Bark 3.0 Pro by Conway Research, a fine-tune of NVIDIA Parakeet \
                      TDT 0.6B v3, licensed under CC BY 4.0. Converted to GGUF and quantized \
                      to Q8_0 by joshthomasdev.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static UNDERDOG_BARK_3_CLEAN: GgufModelInfo = GgufModelInfo {
    display_name: "Underdog Bark 3.0 Clean",
    description: "Conway Research's other English Parakeet v3 fine-tune (the Clean variant), \
                  with word timestamps.",
    artifact: GgufArtifact {
        repository: "joshthomasdev/underdog-bark-3.0-clean-gguf",
        revision: "868701fd53d62c59d759ed1d79e095118f3fa7b9",
        filename: "underdog-bark-3.0-clean-Q8_0.gguf",
        stored_as: None,
        bytes: 739_508_480,
        sha256: "42ec2f70a3d14842e322391baf5186b2829f271cc7e396aed25580135ae46fae",
        architecture: "parakeet",
        variant: "tdt-0.6b-bark-3.0-clean",
    },
    languages: &["en"],
    detects_language: false,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: CC_BY_4_URL,
        attribution: "Underdog Bark 3.0 Clean by Conway Research, a fine-tune of NVIDIA \
                      Parakeet TDT 0.6B v3, licensed under CC BY 4.0. Converted to GGUF and \
                      quantized to Q8_0 by joshthomasdev.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static QWENCLEO_ASR: GgufModelInfo = GgufModelInfo {
    display_name: "QwenCleo-ASR 1.7B",
    description: "A Qwen3-ASR 1.7B fine-tune for Egyptian Arabic and Arabic-English mixed \
                  speech. Large download; no timestamps.",
    artifact: GgufArtifact {
        repository: "reomar15/QwenCleo-ASR-transcribe-cpp-GGUF",
        revision: "08c66976a0496e1e3f1a88965eea123631e634fa",
        filename: "QwenCleo-ASR-1.7B-Q8_0.gguf",
        stored_as: None,
        bytes: 2_185_030_816,
        sha256: "43bae9d5d7a26684b4a0faf1abc6e872b5825cc9147dbb7200da9ff4c5d12f87",
        architecture: "qwen3_asr",
        variant: "qwen3-asr-1.7b",
    },
    // It always runs with the Arabic hint; English mixed into the Arabic is
    // transcribed too.
    languages: &["ar"],
    detects_language: false,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "QwenCleo-ASR by Mohammed Aly, a fine-tune of Qwen3-ASR 1.7B (Qwen team, \
                      Alibaba Cloud), licensed under the Apache License 2.0. Converted to GGUF \
                      and quantized to Q8_0 by reomar15.",
    },
    recommended_memory_bytes: 16 * GIB,
};

static SENSEVOICE_SMALL: GgufModelInfo = GgufModelInfo {
    display_name: "SenseVoice Small",
    description: "Alibaba's small, very fast model for Chinese, Cantonese, English, Japanese \
                  and Korean. No timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/SenseVoiceSmall-gguf",
        revision: "4a08b8e900b38a977e32eb08d5d0697d6e72ba04",
        filename: "SenseVoiceSmall-Q8_0.gguf",
        stored_as: None,
        bytes: 252_684_608,
        sha256: "6c759ee4c9748c9b3f7a5a60ca74f0f7e685fb9d45d1378fce7cfd62f59adf29",
        architecture: "sensevoice",
        variant: "sensevoice-small",
    },
    languages: &["zh", "yue", "en", "ja", "ko"],
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::None,
    license: License {
        spdx: None,
        name: "FunASR Model Open Source License Agreement 1.1",
        url: FUNASR_MODEL_LICENSE_URL,
        attribution: "SenseVoice Small by FunAudioLLM (Tongyi Lab, Alibaba Group), under the \
                      FunASR Model Open Source License Agreement. Converted to GGUF and \
                      quantized to Q8_0 by handy-computer.",
    },
    recommended_memory_bytes: 4 * GIB,
};

static COHERE_TRANSCRIBE_2: GgufModelInfo = GgufModelInfo {
    display_name: "Cohere Transcribe 2",
    description: "Cohere Labs' most accurate model for 14 languages, with language detection and word timestamps. Large download, best with a GPU.",
    artifact: GgufArtifact {
        repository: "handy-computer/cohere-transcribe-2.0-gguf",
        revision: "c5ee570b152bafdede71a08da15a10526d889209",
        filename: "cohere-transcribe-2.0-Q8_0.gguf",
        stored_as: None,
        bytes: 2_352_361_856,
        sha256: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
        architecture: "cohere_v2",
        variant: "cohere-transcribe-2.0",
    },
    languages: COHERE_LANGUAGES,
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Cohere Transcribe 2 by Cohere Labs, licensed under the Apache License 2.0. Converted to GGUF and quantized by handy-computer; the weights were not retrained.",
    },
    recommended_memory_bytes: 16 * GIB,
};

static COHERE_TRANSCRIBE_2_NANO: GgufModelInfo = GgufModelInfo {
    display_name: "Cohere Transcribe 2 Nano",
    description: "Cohere Labs' small, fast model for 14 languages, with language detection and word timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/cohere-transcribe-2.0-nano-gguf",
        revision: "e964315c3683c5c767418452ccce0819f455ac11",
        filename: "cohere-transcribe-2.0-nano-Q8_0.gguf",
        stored_as: None,
        bytes: 527_797_280,
        sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
        architecture: "cohere_v2",
        variant: "cohere-transcribe-2.0-nano",
    },
    languages: COHERE_LANGUAGES,
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("Apache-2.0"),
        name: "Apache License 2.0",
        url: APACHE_URL,
        attribution: "Cohere Transcribe 2 Nano by Cohere Labs, licensed under the Apache License 2.0. Converted to GGUF and quantized by handy-computer; the weights were not retrained.",
    },
    recommended_memory_bytes: 8 * GIB,
};

static GIGAAM_MULTILINGUAL: GgufModelInfo = GgufModelInfo {
    display_name: "GigaAM Multilingual v2",
    description: "A model for 21 languages, strongest in Russian and in the languages of Central Asia and the Caucasus, with punctuation and word timestamps.",
    artifact: GgufArtifact {
        repository: "handy-computer/gigaam-multilingual-v2-e2e-rnnt-gguf",
        revision: "900498822f139362454a97a487a9e9778ca57b01",
        filename: "gigaam-multilingual-v2-e2e-rnnt-Q8_0.gguf",
        stored_as: None,
        bytes: 827_548_800,
        sha256: "7918692c4479aef98a73df426df7d0487919676880f5ce667d8c484413cfaf03",
        architecture: "gigaam",
        variant: "gigaam-multilingual-v2-e2e-rnnt",
    },
    languages: GIGAAM_MULTILINGUAL_LANGUAGES,
    detects_language: true,
    accepts_language_hint: true,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("MIT"),
        name: "MIT License",
        url: MIT_URL,
        attribution: "GigaAM Multilingual v2 (e2e RNN-T) by the GigaChat Team, MIT License. Converted to GGUF and quantized by handy-computer; the weights were not retrained.",
    },
    recommended_memory_bytes: 8 * GIB,
};

// One block between Parakeet's subsampling and its first Conformer layer sets
// it apart; transcribe.cpp releases load the file without that block and
// transcribe worse, which is why the workspace patches transcribe-cpp.
static FLUID_SPEECH_PRO: GgufModelInfo = GgufModelInfo {
    display_name: "Fluid Speech Pro",
    description: "FluidVoice's retrained Parakeet v3 for 25 European languages, with word timestamps.",
    artifact: GgufArtifact {
        repository: "TalkMate/fluid-speech-pro-gguf",
        revision: "d59dc79f7e04715c5b0ba07f01106f71ebea97dc",
        filename: "fluid-speech-pro-Q8_0.gguf",
        stored_as: None,
        bytes: 741_819_456,
        sha256: "c3848e98e1c54add4ff425e183b1f8cdb2a54ba6d576d08b07a07855634d693c",
        architecture: "parakeet",
        variant: "tdt-0.6b-fluid-speech-pro",
    },
    languages: PARAKEET_V3_LANGUAGES,
    detects_language: true,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("CC-BY-4.0"),
        name: "Creative Commons Attribution 4.0 International",
        url: "https://creativecommons.org/licenses/by/4.0/legalcode.en#s3a",
        attribution: "Fluid Speech Pro by FluidVoice. Built on NVIDIA Parakeet TDT 0.6B v3 and Moondream Parakeet Ultra, both CC BY 4.0. Converted to GGUF and quantized to Q8_0 by TalkMate. Creative Commons Attribution 4.0 International (CC BY 4.0).",
    },
    recommended_memory_bytes: 8 * GIB,
};

// OpenWhispr publishes Ribbon 1 for NeMo, sherpa-onnx and Core ML only, so this
// file is Librelog's own conversion of it, made and published by
// `.github/workflows/ribbon-1.yaml`.
static RIBBON_1: GgufModelInfo = GgufModelInfo {
    display_name: "OpenWhispr Ribbon 1",
    description: "OpenWhispr's fast model for 25 European languages, trained for dictation, technical terms and spoken code.",
    artifact: GgufArtifact {
        repository: MODEL_RELEASES_REPOSITORY,
        revision: "model-ribbon-1",
        filename: "ribbon-1-Q8_0.gguf",
        stored_as: None,
        bytes: 739_516_864,
        sha256: "1190c446fdd9e476c15c605b074fe2dbc867f91661b5dec5202fea1c2647a323",
        architecture: "parakeet",
        variant: "tdt-0.6b-v3",
    },
    languages: PARAKEET_V3_LANGUAGES,
    detects_language: true,
    accepts_language_hint: false,
    forced_language: None,
    timestamps: TimestampGranularity::Word,
    license: License {
        spdx: Some("AGPL-3.0"),
        name: "GNU Affero General Public License v3.0",
        url: "https://www.gnu.org/licenses/agpl-3.0.html",
        attribution: "Ribbon 1 by OpenWhispr, a fine-tune of NVIDIA Parakeet TDT 0.6B v3 (CC BY 4.0), licensed under the GNU Affero General Public License v3.0. Converted to GGUF and quantized to Q8_0 by Librelog; the weights were not retrained.",
    },
    recommended_memory_bytes: 8 * GIB,
};

// Q4_K_M files of the models that read faster on a CPU that way, by
// transcribe.cpp's published timings (its `catalog/*.json`, a Ryzen 7 PRO 4750U
// on 35 s of speech): 18% less time for Cohere Transcribe 2, 17% for GigaAM
// Multilingual, 12% for Voxtral, 11% for Qwen3-ASR, 8% for Cohere 2 Nano, 7%
// and 4% for the Canaries and 3% for Whisper large-v3-turbo, with word errors
// within 0.2 points on LibriSpeech. The Parakeet family, Nemotron, SenseVoice
// and Granite are slower in Q4 than in Q8_0, so they have no lighter file.
static WHISPER_LARGE_V3_TURBO_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/whisper-large-v3-turbo-gguf",
    revision: "18ada752005f5fddef499256f9a458d0b37a203a",
    filename: "whisper-large-v3-turbo-Q4_K_M.gguf",
    stored_as: None,
    bytes: 536_069_696,
    sha256: "c6e172d0074f0fa9440b88247854b50643cd4bb58b8515c797bbed16d858c7df",
    architecture: "whisper",
    variant: "whisper-large-v3-turbo",
};

static QWEN3_ASR_0_6B_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/Qwen3-ASR-0.6B-gguf",
    revision: "e4e16599b900eb0cb36e524514756bb92eb092b7",
    filename: "Qwen3-ASR-0.6B-Q4_K_M.gguf",
    stored_as: None,
    bytes: 589_560_480,
    sha256: "5b58f32a58ffa2c8783e0b0963485623e286e6272d953dfc9e28bc3447dee0c0",
    architecture: "qwen3_asr",
    variant: "qwen3-asr-0.6b",
};

static QWEN3_ASR_1_7B_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/Qwen3-ASR-1.7B-gguf",
    revision: "0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f",
    filename: "Qwen3-ASR-1.7B-Q4_K_M.gguf",
    stored_as: None,
    bytes: 1_319_830_496,
    sha256: "b7afe3674f653fa84f712ed2440353c6e7cf7f93697fef76b05a26538b24844e",
    architecture: "qwen3_asr",
    variant: "qwen3-asr-1.7b",
};

static COHERE_TRANSCRIBE_2_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/cohere-transcribe-2.0-gguf",
    revision: "c5ee570b152bafdede71a08da15a10526d889209",
    filename: "cohere-transcribe-2.0-Q4_K_M.gguf",
    stored_as: None,
    bytes: 1_404_711_296,
    sha256: "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
    architecture: "cohere_v2",
    variant: "cohere-transcribe-2.0",
};

static COHERE_TRANSCRIBE_2_NANO_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/cohere-transcribe-2.0-nano-gguf",
    revision: "e964315c3683c5c767418452ccce0819f455ac11",
    filename: "cohere-transcribe-2.0-nano-Q4_K_M.gguf",
    stored_as: None,
    bytes: 334_728_224,
    sha256: "96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81",
    architecture: "cohere_v2",
    variant: "cohere-transcribe-2.0-nano",
};

static GIGAAM_MULTILINGUAL_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/gigaam-multilingual-v2-e2e-rnnt-gguf",
    revision: "900498822f139362454a97a487a9e9778ca57b01",
    filename: "gigaam-multilingual-v2-e2e-rnnt-Q4_K_M.gguf",
    stored_as: None,
    bytes: 465_101_952,
    sha256: "787de12c943d14c947376447260da75272e92a1ff3eb981203b3985fb82379b6",
    architecture: "gigaam",
    variant: "gigaam-multilingual-v2-e2e-rnnt",
};

static CANARY_1B_V2_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/canary-1b-v2-gguf",
    revision: "58d13c2c0102229aad45f7e19a77ddc42b41dd9a",
    filename: "canary-1b-v2-Q4_K_M.gguf",
    stored_as: None,
    bytes: 735_476_448,
    sha256: "49e0a67e219bec95a254c2348460b6350e75a7ac6f93a131e48244b4c7cb53b9",
    architecture: "canary",
    variant: "canary-1b-v2",
};

static CANARY_180M_FLASH_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/canary-180m-flash-gguf",
    revision: "46b86384d1db59108d6e060a0fc00924cb58499f",
    filename: "canary-180m-flash-Q4_K_M.gguf",
    stored_as: None,
    bytes: 139_223_840,
    sha256: "0bcbac1d05674625393ac6be663a04d34341e39ea14cd172d4cd35d958343da8",
    architecture: "canary",
    variant: "canary-180m-flash",
};

static VOXTRAL_MINI_3B_LIGHT: GgufArtifact = GgufArtifact {
    repository: "handy-computer/Voxtral-Mini-3B-2507-gguf",
    revision: "5690205813042c07cbaa86d2a9dcc585fcd31304",
    filename: "Voxtral-Mini-3B-2507-Q4_K_M.gguf",
    stored_as: None,
    bytes: 2_984_721_056,
    sha256: "3a6717aa8f8989108d260cbd237584289eec43cc987e10133c33643515936205",
    architecture: "voxtral",
    variant: "voxtral-mini-3b-2507",
};

pub(crate) fn light(model: GgufModel) -> Option<&'static GgufArtifact> {
    match model {
        GgufModel::WhisperLargeV3Turbo => Some(&WHISPER_LARGE_V3_TURBO_LIGHT),
        GgufModel::Qwen3Asr06B => Some(&QWEN3_ASR_0_6B_LIGHT),
        GgufModel::Qwen3Asr17B => Some(&QWEN3_ASR_1_7B_LIGHT),
        GgufModel::CohereTranscribe2 => Some(&COHERE_TRANSCRIBE_2_LIGHT),
        GgufModel::CohereTranscribe2Nano => Some(&COHERE_TRANSCRIBE_2_NANO_LIGHT),
        GgufModel::GigaAmMultilingual => Some(&GIGAAM_MULTILINGUAL_LIGHT),
        GgufModel::Canary1bV2 => Some(&CANARY_1B_V2_LIGHT),
        GgufModel::Canary180mFlash => Some(&CANARY_180M_FLASH_LIGHT),
        GgufModel::VoxtralMini3B => Some(&VOXTRAL_MINI_3B_LIGHT),
        _ => None,
    }
}

pub(crate) fn info(model: GgufModel) -> &'static GgufModelInfo {
    match model {
        GgufModel::WhisperLargeV3Turbo => &WHISPER_LARGE_V3_TURBO,
        GgufModel::ParakeetTdtV3 => &PARAKEET_TDT_V3,
        GgufModel::ParakeetUltra => &PARAKEET_ULTRA,
        GgufModel::Qwen3Asr06B => &QWEN3_ASR_0_6B,
        GgufModel::Qwen3Asr17B => &QWEN3_ASR_1_7B,
        GgufModel::CohereTranscribe => &COHERE_TRANSCRIBE,
        GgufModel::GigaAmV3 => &GIGAAM_V3,
        GgufModel::NbWhisperMedium => &NB_WHISPER_MEDIUM,
        GgufModel::IvritWhisperLargeV3Turbo => &IVRIT_WHISPER_LARGE_V3_TURBO,
        GgufModel::Nemotron35Asr => &NEMOTRON_3_5_ASR,
        GgufModel::WhisperSmall => &WHISPER_SMALL,
        GgufModel::WhisperSmallEn => &WHISPER_SMALL_EN,
        GgufModel::WhisperBase => &WHISPER_BASE,
        GgufModel::WhisperBaseEn => &WHISPER_BASE_EN,
        GgufModel::WhisperTiny => &WHISPER_TINY,
        GgufModel::WhisperTinyEn => &WHISPER_TINY_EN,
        GgufModel::DistilWhisperPtBr => &DISTIL_WHISPER_PT_BR,
        GgufModel::KbWhisperMedium => &KB_WHISPER_MEDIUM,
        GgufModel::ParakeetTdtV2 => &PARAKEET_TDT_V2,
        GgufModel::GraniteSpeech5 => &GRANITE_SPEECH_5,
        GgufModel::MoonshineBase => &MOONSHINE_BASE,
        GgufModel::MoonshineTiny => &MOONSHINE_TINY,
        GgufModel::Canary1bV2 => &CANARY_1B_V2,
        GgufModel::Canary180mFlash => &CANARY_180M_FLASH,
        GgufModel::VoxtralMini3B => &VOXTRAL_MINI_3B,
        GgufModel::Orukeet => &ORUKEET,
        GgufModel::UnderdogBark3Pro => &UNDERDOG_BARK_3_PRO,
        GgufModel::UnderdogBark3Clean => &UNDERDOG_BARK_3_CLEAN,
        GgufModel::QwenCleoAsr => &QWENCLEO_ASR,
        GgufModel::SenseVoiceSmall => &SENSEVOICE_SMALL,
        GgufModel::CohereTranscribe2 => &COHERE_TRANSCRIBE_2,
        GgufModel::CohereTranscribe2Nano => &COHERE_TRANSCRIBE_2_NANO,
        GgufModel::GigaAmMultilingual => &GIGAAM_MULTILINGUAL,
        GgufModel::FluidSpeechPro => &FLUID_SPEECH_PRO,
        GgufModel::Ribbon1 => &RIBBON_1,
    }
}
