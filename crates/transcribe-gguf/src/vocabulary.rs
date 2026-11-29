//! The context prompt Whisper and Qwen3-ASR read the dictation vocabulary
//! from: the terms in priority order, comma-separated so the echo filter in
//! `session` can recognise the list, and only those that fit the model's
//! prompt slot. Other families (Parakeet, Cohere, GigaAM, Nemotron)
//! have no slot for it and get no prompt.
//!
//! Adapted from anomalyco/hex at 96d8ed31 (`src/dictation/vocabulary.rs`,
//! `src/transcription/gguf_session.rs`).

/// The most tokens of terms a model of `architecture` reads. Whisper's
/// previous-text slot holds 223 tokens and transcribe.cpp keeps its last
/// ones when the prompt overflows, which would drop the most important terms
/// first, so the list stays well inside it. Qwen3-ASR's system message
/// shares the context window with the audio and the answer.
pub(crate) fn prompt_budget(architecture: &str) -> Option<usize> {
    match architecture {
        "whisper" => Some(192),
        "qwen3_asr" => Some(256),
        _ => None,
    }
}

/// How many of the most important terms a strong weight lists a second time.
const REPEATED_TERMS: usize = 3;

/// How strongly a run's vocabulary pulls the model's spelling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VocabularyWeight {
    /// The terms that fit half the prompt slot, so fewer words lean on them.
    Light,
    #[default]
    Normal,
    /// The terms that fit, then the most important ones again at the end of
    /// the prompt, the text nearest the audio, while they still fit.
    Strong,
}

/// The prompt for `terms`, most important first, with each term that
/// `tokens` says still fits `budget` (halved for a light weight); a term that
/// does not is skipped, not the ones after it. `None` without a usable term.
/// Terms with the list's own separators, or with bracketed text a tokenizer
/// may read as a control token (which fails the run), are left out.
pub(crate) fn prompt(
    terms: &[String],
    budget: usize,
    weight: VocabularyWeight,
    tokens: impl Fn(&str) -> usize,
) -> Option<String> {
    let budget = match weight {
        VocabularyWeight::Light => budget / 2,
        VocabularyWeight::Normal | VocabularyWeight::Strong => budget,
    };
    let mut kept: Vec<&str> = Vec::new();
    let mut prompt = String::new();
    for term in terms {
        let term = term.trim();
        if term.is_empty()
            || term.contains([',', ';', '\n', '<', '>', '[', ']'])
            || kept.iter().any(|seen| seen.eq_ignore_ascii_case(term))
        {
            continue;
        }
        let candidate = if prompt.is_empty() {
            term.to_string()
        } else {
            format!("{prompt}, {term}")
        };
        if tokens(&candidate) > budget {
            continue;
        }
        kept.push(term);
        prompt = candidate;
    }
    if weight == VocabularyWeight::Strong {
        for term in kept.iter().take(REPEATED_TERMS) {
            let candidate = format!("{prompt}, {term}");
            if tokens(&candidate) > budget {
                break;
            }
            prompt = candidate;
        }
    }
    (!prompt.is_empty()).then_some(prompt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(list: &[&str]) -> Vec<String> {
        list.iter().map(|term| term.to_string()).collect()
    }

    fn chars(text: &str) -> usize {
        text.chars().count()
    }

    #[test]
    fn the_prompt_lists_the_terms_that_fit_the_budget_in_order() {
        let list = terms(&[
            "Librelog",
            " Ottobit ",
            "librelog",
            "a, b",
            "<|en|>",
            "Kubernetes",
        ]);
        assert_eq!(
            prompt(&list, 100, VocabularyWeight::Normal, chars).as_deref(),
            Some("Librelog, Ottobit, Kubernetes")
        );
        assert_eq!(
            prompt(
                &list,
                "Librelog, Ottobit".len(),
                VocabularyWeight::Normal,
                chars
            )
            .as_deref(),
            Some("Librelog, Ottobit")
        );
        assert_eq!(prompt(&list, 3, VocabularyWeight::Normal, chars), None);
        assert_eq!(
            prompt(
                &terms(&["Librelog", "Kubernetes", "Helm"]),
                "Librelog, Helm".len(),
                VocabularyWeight::Normal,
                chars
            )
            .as_deref(),
            Some("Librelog, Helm")
        );
        assert_eq!(prompt(&[], 100, VocabularyWeight::Normal, chars), None);
        assert_eq!(
            prompt(&terms(&["  ", ""]), 100, VocabularyWeight::Normal, chars),
            None
        );
    }

    #[test]
    fn a_light_weight_lists_half_the_terms_and_a_strong_one_repeats_the_first() {
        let list = terms(&["Librelog", "Ottobit", "Kubernetes", "Helm"]);
        let normal = "Librelog, Ottobit, Kubernetes, Helm";
        assert_eq!(
            prompt(&list, normal.len(), VocabularyWeight::Normal, chars).as_deref(),
            Some(normal)
        );
        assert_eq!(
            prompt(&list, normal.len(), VocabularyWeight::Light, chars).as_deref(),
            Some("Librelog, Ottobit")
        );
        assert_eq!(
            prompt(&list, normal.len(), VocabularyWeight::Strong, chars).as_deref(),
            Some(normal)
        );
        assert_eq!(
            prompt(&list, 100, VocabularyWeight::Strong, chars).as_deref(),
            Some("Librelog, Ottobit, Kubernetes, Helm, Librelog, Ottobit, Kubernetes")
        );
    }

    #[test]
    fn only_whisper_and_qwen3_asr_read_a_prompt() {
        assert!(prompt_budget("whisper").is_some());
        assert!(prompt_budget("qwen3_asr").is_some());
        for architecture in ["parakeet", "cohere_asr", "gigaam", "nemotron"] {
            assert_eq!(prompt_budget(architecture), None, "{architecture}");
        }
    }
}
