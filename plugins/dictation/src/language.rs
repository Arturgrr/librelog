//! Which of the person's languages a dictation was spoken in, read from its
//! text, for models that don't say: dictation then offers to switch to it.

use std::str::FromStr;

use anlg_language::ISO639;

/// Fewer words than this say too little to tell languages apart.
const MIN_WORDS: usize = 4;

/// The candidate `text` reads as, as given (BCP-47); none for a short text,
/// fewer than two distinct candidates, or codes it doesn't know.
pub(crate) fn dictation_language(text: &str, candidates: &[String]) -> Option<String> {
    if text.split_whitespace().count() < MIN_WORDS {
        return None;
    }
    let codes: Vec<ISO639> = candidates
        .iter()
        .filter_map(|candidate| ISO639::from_str(base(candidate)).ok())
        .collect();
    let detected = anlg_language::dominant_language([text], &codes)?;
    candidates
        .iter()
        .find(|candidate| ISO639::from_str(base(candidate)).ok() == Some(detected))
        .cloned()
}

fn base(code: &str) -> &str {
    code.split(['-', '_']).next().unwrap_or(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_which_of_the_persons_languages_a_dictation_was_in() {
        let languages = ["en".to_string(), "pt-BR".to_string()];
        assert_eq!(
            dictation_language(
                "Amanhã eu vou mandar o relatório para a equipe toda",
                &languages
            )
            .as_deref(),
            Some("pt-BR")
        );
        assert_eq!(
            dictation_language("Tomorrow I will send the report to the team", &languages)
                .as_deref(),
            Some("en")
        );
        assert_eq!(dictation_language("Olá tudo bem", &languages), None);
        assert_eq!(
            dictation_language(
                "Amanhã eu vou mandar o relatório",
                &["pt".to_string(), "pt-BR".to_string()]
            ),
            None
        );
    }
}
