//! A meeting transcript's words, one channel at a time, without what the
//! speech model invented, and with the Dictionary's misheard spellings
//! written as their terms. Words are the provider's: each may carry its own
//! leading space and punctuation, and a word may hold several tokens
//! ("Amara.org").
//!
//! Only text no meeting says is removed: a run of words repeated back to back
//! far more often than people repeat themselves (a decoder loop), a subtitle
//! credit that names a subtitler anywhere, and the other credits
//! ([`crate::credits`]) when they end the channel.

use crate::credits;
use crate::vocabulary::{VocabularyEntry, misheard};

/// Longest run of words a loop repeats.
const MAX_LOOP_WORDS: usize = 12;

/// Fewest back-to-back copies of a run of `words` words that make a loop.
/// People say "no, no, no" or a phrase twice; a model stuck in a loop says it
/// many more times.
fn loop_copies(words: usize) -> usize {
    if words == 1 {
        10
    } else {
        4.max(20usize.div_ceil(words))
    }
}

/// For each of `words`, in the order said on one channel, whether the model
/// invented it. A loop keeps its first copy.
pub fn invented_words(words: &[&str]) -> Vec<bool> {
    let mut invented = vec![false; words.len()];
    let keyed: Vec<(usize, String)> = words
        .iter()
        .enumerate()
        .filter_map(|(index, word)| {
            let key = credits::tokens_of(word).join(" ");
            (!key.is_empty()).then_some((index, key))
        })
        .collect();
    mark_loops(&keyed, &mut invented);
    mark_credits(words, &mut invented);
    invented
}

fn mark_loops(keyed: &[(usize, String)], invented: &mut [bool]) {
    let same = |a: usize, b: usize, length: usize| {
        (0..length).all(|offset| keyed[a + offset].1 == keyed[b + offset].1)
    };
    let mut at = 0;
    while at < keyed.len() {
        let mut best: Option<(usize, usize)> = None;
        for length in 1..=MAX_LOOP_WORDS {
            if at + length * 2 > keyed.len() {
                break;
            }
            let mut copies = 1;
            while at + (copies + 1) * length <= keyed.len()
                && same(at, at + copies * length, length)
            {
                copies += 1;
            }
            if copies >= loop_copies(length)
                && best.is_none_or(|(words, times)| length * copies > words * times)
            {
                best = Some((length, copies));
            }
        }
        match best {
            Some((length, copies)) => {
                for (index, _) in &keyed[at + length..at + length * copies] {
                    invented[*index] = true;
                }
                at += length * copies;
            }
            None => at += 1,
        }
    }
}

/// The tokens of the words not yet invented, each with its word and whether
/// it starts or ends that word.
fn kept_tokens(words: &[&str], invented: &[bool]) -> Vec<(usize, String, bool, bool)> {
    let mut out = Vec::new();
    for (index, word) in words.iter().enumerate() {
        if invented[index] {
            continue;
        }
        let tokens = credits::tokens_of(word);
        let last = tokens.len().saturating_sub(1);
        for (position, token) in tokens.into_iter().enumerate() {
            out.push((index, token, position == 0, position == last));
        }
    }
    out
}

/// Whether `credit` is said at `at` in `tokens`, starting and ending on word
/// boundaries.
fn credit_at(tokens: &[(usize, String, bool, bool)], at: usize, credit: &[String]) -> bool {
    let Some(end) = at
        .checked_add(credit.len())
        .filter(|end| *end <= tokens.len())
    else {
        return false;
    };
    !credit.is_empty()
        && tokens[at].2
        && tokens[end - 1].3
        && tokens[at..end]
            .iter()
            .map(|(_, token, _, _)| token)
            .eq(credit.iter())
}

fn mark_credits(words: &[&str], invented: &mut [bool]) {
    let tokens = kept_tokens(words, invented);
    let signatures = credits::signature_credits();
    let mut at = 0;
    while at < tokens.len() {
        match signatures
            .iter()
            .find(|credit| credit_at(&tokens, at, credit))
        {
            Some(credit) => {
                for (index, ..) in &tokens[at..at + credit.len()] {
                    invented[*index] = true;
                }
                at += credit.len();
            }
            None => at += 1,
        }
    }

    let all = credits::all_credits();
    loop {
        let tokens = kept_tokens(words, invented);
        let Some(credit) = all.iter().find(|credit| {
            tokens
                .len()
                .checked_sub(credit.len())
                .is_some_and(|at| credit_at(&tokens, at, credit))
        }) else {
            break;
        };
        for (index, ..) in &tokens[tokens.len() - credit.len()..] {
            invented[*index] = true;
        }
    }
}

/// How each of `words`, in the order said on one channel, reads with the
/// Dictionary's misheard spellings written as their terms: `None` keeps a
/// word, `Some(text)` rewrites it, and `Some("")` folds it into the word
/// before, whose rewrite already holds it. A spelling is matched whole words
/// in any case, so "next" never rewrites the "Next" of "Next.js".
pub fn misheard_words(words: &[&str], vocabulary: &[VocabularyEntry]) -> Vec<Option<String>> {
    let mut fixed = vec![None; words.len()];
    let mut spellings: Vec<(&str, Vec<String>)> = misheard(vocabulary)
        .into_iter()
        .flat_map(|(term, spellings)| {
            spellings
                .into_iter()
                .map(move |spelling| (term, credits::tokens_of(spelling)))
        })
        .filter(|(_, tokens)| !tokens.is_empty())
        .collect();
    if spellings.is_empty() {
        return fixed;
    }
    spellings.sort_by_key(|(_, tokens)| std::cmp::Reverse(tokens.len()));

    let tokens = kept_tokens(words, &vec![false; words.len()]);
    let mut at = 0;
    while at < tokens.len() {
        let Some((term, spelling)) = spellings
            .iter()
            .find(|(_, spelling)| credit_at(&tokens, at, spelling))
        else {
            at += 1;
            continue;
        };
        let first = tokens[at].0;
        let last = tokens[at + spelling.len() - 1].0;
        let start = words[first]
            .char_indices()
            .find(|(_, c)| c.is_alphanumeric())
            .map_or(0, |(index, _)| index);
        let end = words[last]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_alphanumeric())
            .map_or(words[last].len(), |(index, c)| index + c.len_utf8());
        fixed[first] = Some(format!(
            "{}{}{}",
            &words[first][..start],
            term,
            &words[last][end..]
        ));
        for word in fixed.iter_mut().take(last + 1).skip(first + 1) {
            *word = Some(String::new());
        }
        at += spelling.len();
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(words: &[&str]) -> String {
        words
            .iter()
            .zip(invented_words(words))
            .filter(|(_, invented)| !invented)
            .map(|(word, _)| *word)
            .collect()
    }

    fn split(text: &str) -> Vec<String> {
        text.split_inclusive(' ').map(str::to_owned).collect()
    }

    #[test]
    fn a_decoder_loop_keeps_one_copy_but_people_repeating_themselves_are_kept() {
        let looped = split(&format!(
            "We ship on Friday. {}Next topic.",
            "I will send the notes. ".repeat(6)
        ));
        let looped: Vec<&str> = looped.iter().map(String::as_str).collect();
        assert_eq!(
            kept(&looped),
            "We ship on Friday. I will send the notes. Next topic."
        );

        let thanks = split(&"Thank you. ".repeat(12));
        let thanks: Vec<&str> = thanks.iter().map(String::as_str).collect();
        assert_eq!(kept(&thanks), "Thank you. ");

        for said in [
            "No, no, no, that is not what I meant.",
            "Okay okay okay okay, let's start.",
            "I think, I think, I think we should wait.",
            "Ha ha ha ha ha ha ha, that was good.",
        ] {
            let words = split(said);
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            assert_eq!(kept(&words), said);
        }
    }

    #[test]
    fn a_subtitler_credit_goes_anywhere_and_a_thanks_for_watching_only_at_the_end() {
        let words = split(
            "Let's review the budget. Legendas pela comunidade Amara.org Then the hiring plan. Obrigado por assistir!",
        );
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        assert_eq!(
            kept(&words),
            "Let's review the budget. Then the hiring plan. "
        );

        let said = split("Thanks for watching the demo, everyone. Questions?");
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        assert_eq!(
            kept(&said),
            "Thanks for watching the demo, everyone. Questions?"
        );
    }

    #[test]
    fn misheard_spellings_become_their_terms_across_words() {
        let vocabulary = [
            VocabularyEntry {
                term: "Kubernetes".into(),
                sounds_like: vec!["Cooper Netties".into(), "kubernetis".into()],
            },
            VocabularyEntry {
                term: "Next.js".into(),
                sounds_like: vec!["next jay ess".into()],
            },
        ];
        let words = [
            " We",
            " moved",
            " to",
            " cooper",
            " netties,",
            " and",
            " Kubernetis.",
            " Next.js",
            " is",
            " next.",
        ];
        assert_eq!(
            misheard_words(&words, &vocabulary),
            vec![
                None,
                None,
                None,
                Some(" Kubernetes,".into()),
                Some(String::new()),
                None,
                Some(" Kubernetes.".into()),
                None,
                None,
                None,
            ]
        );
    }
}
