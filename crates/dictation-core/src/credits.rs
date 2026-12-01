//! Text a speech model invents that nobody said. Models trained on subtitled
//! video (Whisper, Cohere Transcribe) learned that broadcast audio ends with
//! a credit line or a thanks for watching, and on a trailing pause or breath
//! they can append one; on near-silence they answer with a lone "Thank you."
//! Only a credit at the very end is removed; the same words anywhere else are
//! kept. A thanks for watching is a real sentence too, so a dictation that
//! genuinely ends with it loses it.
//!
//! Adapted from anomalyco/hex at 96d8ed31 (`src/transcription/subtitle_credits.rs`);
//! the Portuguese, Spanish and English credits and the lone thanks are Librelog's.

/// Credits seen appended to transcripts, matched case-insensitively on their
/// letters and digits alone, so punctuation and hyphens may differ. Folding
/// is Unicode-aware, so Cyrillic П and п match; Turkish `İ` and `I` both
/// fold to `i`: lowercasing leaves a combining dot that is dropped, and the
/// dotless `ı` counts as `i`. Accents still count: "vídeo" is not "video".
const CREDITS: &[&str] = &[
    "İzlediğiniz için teşekkür ederim",
    "Продолжение следует",
    "Obrigado por assistir",
    "Obrigada por assistir",
    "Obrigado por assistirem",
    "Obrigado por assistir o vídeo",
    "Obrigado por assistir ao vídeo",
    "Inscreva-se no canal",
    "Não se esqueça de se inscrever no canal",
    "Gracias por ver",
    "Gracias por ver el video",
    "Gracias por ver el vídeo",
    "Suscríbete al canal",
    "Thanks for watching",
    "Thank you for watching",
];

/// Credits that name a subtitler or the Amara.org community: nobody says
/// them in a meeting, so a meeting transcript loses them wherever they are.
const SIGNATURE_CREDITS: &[&str] = &[
    "Sous-titrage Société Radio-Canada",
    "Sous-titrage ST' 501",
    "Sous-titres réalisés par la communauté d'Amara.org",
    "Sous-titres par la communauté d'Amara.org",
    "Subtitles by the Amara.org community",
    "Untertitel der Amara.org-Community",
    "Altyazı M.K.",
    "Altyazı M.",
    "Субтитры сделал DimaTorzok",
    "Субтитры делал DimaTorzok",
    "Субтитры создавались сообществом Amara.org",
    "Редактор субтитров А.Семкин Корректор А.Егорова",
    "Редактор субтитров А.Синецкая Корректор А.Егорова",
    "Legendas pela comunidade Amara.org",
    "Legendas pela comunidade do Amara.org",
    "Legendado pela comunidade Amara.org",
    "Subtítulos realizados por la comunidad de Amara.org",
    "Subtítulos por la comunidad de Amara.org",
];

/// What models answer near-silence with. Removed only when it is the whole
/// transcript and the speech detector did not confirm anyone spoke.
const THANKS: &[&str] = &[
    "Thank you",
    "Thank you very much",
    "Thank you so much",
    "Thanks",
    "Obrigado",
    "Obrigada",
    "Muito obrigado",
    "Muito obrigada",
    "Gracias",
    "Muchas gracias",
];

/// A combining mark such as the dot Turkish lowercasing leaves behind (`İ`
/// becomes `i` + U+0307).
fn is_combining(character: char) -> bool {
    matches!(character, '\u{0300}'..='\u{036F}')
}

/// `text` lowercased and folded so Turkish case and dot rules do not matter.
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|character| !is_combining(*character))
        .map(|character| match character {
            'ı' => 'i',
            other => other,
        })
        .collect()
}

/// Each run of letters or digits in `text`, folded, with its byte offset.
pub(crate) fn tokens(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        if character.is_alphanumeric() {
            start.get_or_insert(index);
        } else if is_combining(character) && start.is_some() {
            // A mark inside a word never splits the token, so the offsets of
            // the tokens after it stay on the original text.
        } else if let Some(begin) = start.take() {
            out.push((begin, fold(&text[begin..index])));
        }
    }
    if let Some(begin) = start {
        out.push((begin, fold(&text[begin..])));
    }
    out
}

pub(crate) fn tokens_of(text: &str) -> Vec<String> {
    tokens(text).into_iter().map(|(_, token)| token).collect()
}

/// How many letter-or-digit runs `text` has.
pub fn token_count(text: &str) -> usize {
    tokens(text).len()
}

/// The tokens of every credit, the signature ones included.
pub(crate) fn all_credits() -> Vec<Vec<String>> {
    CREDITS
        .iter()
        .chain(SIGNATURE_CREDITS)
        .map(|credit| tokens_of(credit))
        .collect()
}

/// The tokens of the credits that name a subtitler.
pub(crate) fn signature_credits() -> Vec<Vec<String>> {
    SIGNATURE_CREDITS
        .iter()
        .map(|credit| tokens_of(credit))
        .collect()
}

/// `text` without the credits it ends with, and how many letter-or-digit
/// runs were removed; `None` when it ends with none.
pub fn strip(text: &str) -> Option<(String, usize)> {
    let tokens = tokens(text);
    let credits = all_credits();
    let mut end = tokens.len();
    'credits: loop {
        for credit in &credits {
            let length = credit.len();
            if length <= end
                && tokens[end - length..end]
                    .iter()
                    .map(|(_, token)| token)
                    .eq(credit.iter())
            {
                end -= length;
                continue 'credits;
            }
        }
        break;
    }
    if end == tokens.len() {
        return None;
    }
    let kept = text[..tokens[end].0].trim_end_matches(|character: char| {
        character.is_whitespace() || matches!(character, ',' | ';' | ':' | '-' | '–' | '—')
    });
    Some((kept.to_string(), tokens.len() - end))
}

/// A dictation's transcript without the text models invent: the subtitle
/// credits it ends with and, unless the speech detector confirmed someone
/// spoke (`speech_confirmed`), a transcript that is only a thanks.
pub fn drop_ghost_text(text: &str, speech_confirmed: bool) -> String {
    let text = strip(text).map_or_else(|| text.trim().to_string(), |(kept, _)| kept);
    let words = tokens_of(&text);
    if !speech_confirmed && THANKS.iter().any(|thanks| tokens_of(thanks) == words) {
        return String::new();
    }
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_trailing_subtitle_credit_is_removed() {
        assert_eq!(
            strip("La réunion est reportée. Sous-titrage Société Radio-Canada"),
            Some(("La réunion est reportée.".into(), 5))
        );
        assert_eq!(
            strip(" Sous-titrage Société Radio-Canada "),
            Some((String::new(), 5))
        );
        assert_eq!(
            strip("Sous-titrage Société Radio-Canada, c'est ce qu'on voit à la fin."),
            None
        );
        assert_eq!(strip("J'écoute Radio-Canada"), None);
        assert_eq!(strip(""), None);
        assert_eq!(token_count("d'Amara.org"), 3);
    }

    #[test]
    fn turkish_and_russian_credits_fold_case_and_dots() {
        assert_eq!(
            strip("Toplantı yarına kaldı. İZLEDİĞİNİZ İÇİN TEŞEKKÜR EDERİM"),
            Some(("Toplantı yarına kaldı.".into(), 4))
        );
        assert_eq!(
            strip("Встреча перенесена. продолжение следует…"),
            Some(("Встреча перенесена.".into(), 2))
        );
        assert_eq!(
            strip("cafe\u{0301}. Altyazı M.K."),
            Some(("cafe\u{0301}.".into(), 3))
        );
    }

    #[test]
    fn portuguese_and_spanish_credits_are_removed_only_at_the_end() {
        assert_eq!(
            strip("A reunião ficou para amanhã. Legendas pela comunidade Amara.org"),
            Some(("A reunião ficou para amanhã.".into(), 5))
        );
        // Several credits in a row all go.
        assert_eq!(
            strip("Até amanhã. Obrigado por assistir! Inscreva-se no canal."),
            Some(("Até amanhã.".into(), 7))
        );
        assert_eq!(
            strip("La reunión es mañana. Subtítulos realizados por la comunidad de Amara.org"),
            Some(("La reunión es mañana.".into(), 8))
        );
        assert_eq!(
            strip("Obrigado por assistir à apresentação de ontem."),
            None
        );
    }

    #[test]
    fn a_lone_thanks_is_dropped_unless_speech_was_confirmed() {
        assert_eq!(drop_ghost_text(" Obrigado. ", false), "");
        assert_eq!(drop_ghost_text("Thank you.", false), "");
        assert_eq!(drop_ghost_text("Muito obrigada!", false), "");
        assert_eq!(drop_ghost_text("Obrigado.", true), "Obrigado.");
        assert_eq!(
            drop_ghost_text("Obrigado pela ajuda.", false),
            "Obrigado pela ajuda."
        );
        assert_eq!(
            drop_ghost_text("Fechado. Obrigado por assistir.", true),
            "Fechado."
        );
        assert_eq!(drop_ghost_text("Thanks for watching!", true), "");
    }
}
