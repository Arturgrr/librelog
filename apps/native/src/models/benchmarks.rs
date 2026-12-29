//! How many errors the models of this computer make, as others measured, and
//! which ones to compare. The current app has the same in `model-benchmarks.ts`.

use super::pick::catalog_code;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    model: &'static str,
    language: &'static str,
    /// The errors are in words, or else in characters.
    pub words: bool,
    /// In percent.
    pub value: f64,
    pub dataset: &'static str,
    pub source: &'static str,
}

const FLEURS: &str = "FLEURS test";
const LIBRISPEECH: &str = "LibriSpeech test-clean";
// Hex's model benchmarks (src/transcription/model_benchmarks.rs, MIT,
// Copyright (c) 2026 Christopher Langton): its own runs of transcribe.cpp's
// WER harness at 7045d1c over the full test splits, greedy, no timestamps.
const HEX_RUN: &str = "Hex · transcribe.cpp WER harness 7045d1c";
const MANDARIN_RECORD: &str = "transcribe.cpp benchmark record 7045d1c";
const ULTRA_CARD: &str = "transcribe.cpp conversion benchmark 021aa17d";
// The figures `pick` ranks Hindi by.
const CATALOG: &str = "transcribe.cpp v0.4.1 catalog";
// catalog/*.json at 0.6.0, Q8_0, greedy, no timestamps.
const CATALOG_0_6: &str = "transcribe.cpp v0.6.0 catalog";
const KB_CARD: &str = "KB-Whisper Medium model card";

const fn wer(
    model: &'static str,
    language: &'static str,
    value: f64,
    dataset: &'static str,
    source: &'static str,
) -> Record {
    Record {
        model,
        language,
        words: true,
        value,
        dataset,
        source,
    }
}

const fn cer(
    model: &'static str,
    language: &'static str,
    value: f64,
    dataset: &'static str,
    source: &'static str,
) -> Record {
    Record {
        words: false,
        ..wer(model, language, value, dataset, source)
    }
}

// One of them is 3.14.
#[allow(clippy::approx_constant)]
const RECORDS: &[Record] = &[
    wer("gguf-whisper-large-v3-turbo", "en", 4.38, FLEURS, HEX_RUN),
    wer("gguf-whisper-large-v3-turbo", "ru", 5.36, FLEURS, HEX_RUN),
    wer("gguf-whisper-large-v3-turbo", "no", 8.94, FLEURS, HEX_RUN),
    wer("gguf-whisper-large-v3-turbo", "he", 29.69, FLEURS, HEX_RUN),
    cer("gguf-whisper-large-v3-turbo", "ja", 5.02, FLEURS, HEX_RUN),
    wer("gguf-parakeet-tdt-0.6b-v3", "en", 4.88, FLEURS, HEX_RUN),
    wer("gguf-parakeet-tdt-0.6b-v3", "ru", 6.52, FLEURS, HEX_RUN),
    wer("gguf-parakeet-tdt-0.6b-v3", "fr", 5.35, FLEURS, HEX_RUN),
    wer("gguf-parakeet-tdt-0.6b-v3", "de", 5.17, FLEURS, HEX_RUN),
    wer("gguf-parakeet-tdt-0.6b-v3", "es", 3.78, FLEURS, HEX_RUN),
    wer("gguf-parakeet-tdt-0.6b-v3", "pt", 4.91, FLEURS, HEX_RUN),
    wer("gguf-parakeet-tdt-0.6b-v3", "it", 3.06, FLEURS, HEX_RUN),
    wer("gguf-cohere-transcribe", "en", 5.08, FLEURS, HEX_RUN),
    wer("gguf-cohere-transcribe-2", "en", 3.27, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "pt", 3.54, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "es", 2.92, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "fr", 3.68, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "de", 3.31, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "it", 1.99, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "nl", 4.48, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "pl", 3.72, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "el", 5.32, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "ar", 9.19, FLEURS, CATALOG_0_6),
    cer("gguf-cohere-transcribe-2", "ja", 3.14, FLEURS, CATALOG_0_6),
    cer("gguf-cohere-transcribe-2", "zh", 7.63, FLEURS, CATALOG_0_6),
    cer("gguf-cohere-transcribe-2", "ko", 4.05, FLEURS, CATALOG_0_6),
    wer("gguf-cohere-transcribe-2", "vi", 4.15, FLEURS, CATALOG_0_6),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "en",
        4.05,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "pt",
        4.16,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "es",
        3.31,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "fr",
        4.86,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "de",
        4.4,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "it",
        2.25,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "nl",
        5.38,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "pl",
        6.34,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "el",
        8.07,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "ar",
        10.42,
        FLEURS,
        CATALOG_0_6,
    ),
    cer(
        "gguf-cohere-transcribe-2-nano",
        "ja",
        4.57,
        FLEURS,
        CATALOG_0_6,
    ),
    cer(
        "gguf-cohere-transcribe-2-nano",
        "zh",
        10.04,
        FLEURS,
        CATALOG_0_6,
    ),
    cer(
        "gguf-cohere-transcribe-2-nano",
        "ko",
        4.77,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-cohere-transcribe-2-nano",
        "vi",
        6.71,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "ru",
        4.03,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "en",
        4.52,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "kk",
        4.79,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "ky",
        5.9,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "uz",
        28.9,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "be",
        4.43,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "fr",
        4.36,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "es",
        2.93,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "ka",
        6.51,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "hy",
        4.5,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "ro",
        4.22,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "az",
        6.67,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "tg",
        8.0,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "de",
        3.87,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "it",
        2.04,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "nl",
        4.58,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "pl",
        4.64,
        FLEURS,
        CATALOG_0_6,
    ),
    wer(
        "gguf-gigaam-multilingual-v2",
        "pt",
        4.44,
        FLEURS,
        CATALOG_0_6,
    ),
    cer("gguf-qwen3-asr-0.6b", "zh", 7.57, FLEURS, MANDARIN_RECORD),
    wer("gguf-qwen3-asr-0.6b", "hi", 12.7, FLEURS, CATALOG),
    wer("gguf-gigaam-v3", "ru", 5.37, FLEURS, HEX_RUN),
    wer("gguf-nb-whisper-medium", "no", 6.68, FLEURS, HEX_RUN),
    wer(
        "gguf-ivrit-whisper-large-v3-turbo",
        "he",
        18.45,
        FLEURS,
        HEX_RUN,
    ),
    wer("gguf-nemotron-3.5-asr", "en", 7.91, FLEURS, HEX_RUN),
    wer("gguf-nemotron-3.5-asr", "de", 10.39, FLEURS, HEX_RUN),
    wer("gguf-nemotron-3.5-asr", "hi", 8.6, FLEURS, CATALOG),
    wer("gguf-parakeet-ultra", "en", 1.8, LIBRISPEECH, ULTRA_CARD),
    wer("gguf-kb-whisper-medium", "sv", 6.6, FLEURS, KB_CARD),
    wer("gguf-granite-speech-5.0", "en", 4.77, FLEURS, HEX_RUN),
    wer("gguf-granite-speech-5.0", "fr", 7.08, FLEURS, HEX_RUN),
    wer("gguf-granite-speech-5.0", "de", 5.51, FLEURS, HEX_RUN),
    wer("gguf-granite-speech-5.0", "es", 4.69, FLEURS, HEX_RUN),
    wer("gguf-granite-speech-5.0", "pt", 8.21, FLEURS, HEX_RUN),
    wer("gguf-granite-speech-5.0", "it", 4.24, FLEURS, HEX_RUN),
    cer("gguf-granite-speech-5.0", "ja", 5.04, FLEURS, HEX_RUN),
];

pub fn benchmark(model: &str, language: &str) -> Option<&'static Record> {
    let code = catalog_code(language);
    let mut records = RECORDS.iter();
    records.find(|it| it.model == model && it.language == code)
}

/// The one with the fewest errors, of those measured as the first that was. None
/// when two are as good.
pub fn best(records: &[Option<&Record>]) -> Option<usize> {
    let first = records.iter().flatten().next()?;
    let alike = |it: &&Record| it.words == first.words && it.dataset == first.dataset;
    let mut measured: Vec<_> = records
        .iter()
        .enumerate()
        .filter_map(|(index, it)| Some((index, it.filter(alike)?.value)))
        .collect();
    measured.sort_by(|a, b| a.1.total_cmp(&b.1));
    match measured[..] {
        [(index, lowest), (_, next), ..] if lowest < next => Some(index),
        _ => None,
    }
}

/// As much as this keeps up with a meeting while other apps share the computer.
const LIVE: f64 = 2.;

/// From how many seconds of audio each model took in a second: the first, best
/// for the languages, that keeps up live, or else the fastest, to transcribe
/// after the recording. The answer says which of the two.
pub fn suggest(speeds: &[(String, f64)]) -> Option<(&str, bool)> {
    if let Some((id, _)) = speeds.iter().find(|(_, speed)| *speed >= LIVE) {
        return Some((id, true));
    }
    let mut fastest: Option<&(String, f64)> = None;
    for it in speeds {
        if fastest.is_none_or(|best| it.1 > best.1) {
            fastest = Some(it);
        }
    }
    fastest
        .filter(|(_, speed)| *speed > 0.)
        .map(|(id, _)| (&**id, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_figures_of_the_same_test_are_compared() {
        let of = |model, language| benchmark(model, language);
        let turbo = of("gguf-whisper-large-v3-turbo", "en-US");
        let parakeet = of("gguf-parakeet-tdt-0.6b-v3", "en");
        let ultra = of("gguf-parakeet-ultra", "en");
        assert_eq!(turbo.map(|it| it.value), Some(4.38));
        assert_eq!(
            of("gguf-nb-whisper-medium", "nb").map(|it| it.value),
            Some(6.68)
        );
        assert_eq!(best(&[parakeet, None, turbo]), Some(2));
        // Of another test.
        assert_eq!(best(&[turbo, ultra]), None);
        assert_eq!(best(&[turbo, turbo]), None);
        assert_eq!(best(&[None, None]), None);
    }

    #[test]
    fn the_first_that_keeps_up_is_suggested() {
        let of = |speeds: &[f64]| {
            let named = speeds.iter().enumerate();
            let named: Vec<_> = named.map(|(at, it)| (at.to_string(), *it)).collect();
            suggest(&named).map(|(id, live)| (id.to_owned(), live))
        };
        assert_eq!(of(&[1., 3., 9.]), Some(("1".into(), true)));
        assert_eq!(of(&[0.5, 1.5, 1.5]), Some(("1".into(), false)));
        assert_eq!(of(&[0., 0.]), None);
        assert_eq!(of(&[]), None);
    }
}
