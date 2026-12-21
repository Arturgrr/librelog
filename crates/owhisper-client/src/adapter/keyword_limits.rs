//! How many vocabulary terms each provider accepts. Keywords arrive most
//! relevant first (the meeting's people, then the newest Dictionary terms), so
//! cutting from the end drops the least useful ones instead of failing the
//! request.

pub(crate) struct KeywordLimit {
    pub max_terms: usize,
    pub max_chars: usize,
}

/// `additional_vocab` takes at most 1,000 entries.
pub(crate) const SPEECHMATICS: KeywordLimit = KeywordLimit {
    max_terms: 1000,
    max_chars: usize::MAX,
};

/// `context.terms` shares Soniox's 10,000-character context budget.
pub(crate) const SONIOX: KeywordLimit = KeywordLimit {
    max_terms: usize::MAX,
    max_chars: 8000,
};

/// Azure phrase lists accept far more, but a long list slows recognition.
pub(crate) const AZURE: KeywordLimit = KeywordLimit {
    max_terms: 500,
    max_chars: usize::MAX,
};

/// Whisper-style `prompt` fields (Groq, Together) read at most 224 tokens;
/// about 4 characters a token leaves room for the title.
pub(crate) const WHISPER_PROMPT: KeywordLimit = KeywordLimit {
    max_terms: usize::MAX,
    max_chars: 800,
};

/// The leading `keywords` that fit in `limit`, in order.
pub(crate) fn take_keywords(keywords: &[String], limit: KeywordLimit) -> Vec<String> {
    let mut chars = 0usize;
    let mut taken = Vec::new();
    for keyword in keywords {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            continue;
        }
        if taken.len() >= limit.max_terms {
            break;
        }
        // Separator between terms counts toward the budget too.
        let cost = keyword.chars().count() + usize::from(!taken.is_empty()) * 2;
        if chars.saturating_add(cost) > limit.max_chars {
            break;
        }
        chars += cost;
        taken.push(keyword.to_string());
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn keeps_the_leading_terms_within_the_limits() {
        let keywords = words(&["Ada", "  ", "Librelog", "Grace", "Hopper"]);
        assert_eq!(
            take_keywords(
                &keywords,
                KeywordLimit {
                    max_terms: 2,
                    max_chars: usize::MAX
                }
            ),
            words(&["Ada", "Librelog"])
        );
        assert_eq!(
            take_keywords(
                &keywords,
                KeywordLimit {
                    max_terms: usize::MAX,
                    max_chars: 13
                }
            ),
            words(&["Ada", "Librelog"])
        );
    }
}
