use std::collections::{HashMap, HashSet};

use crate::{SummaryLengthPolicy, collapse_js_whitespace, trim_js};

const MAX_ROLE_LENGTH: usize = 120;
const MAX_ABOUT_LENGTH: usize = 1_000;
const MAX_TERM_LENGTH: usize = 64;
const MAX_MISHEARD_FORMS: usize = 16;

pub const IMAGE_CONTEXT_NOTE: &str = "Attached note images are included as visual context. Use visible text, diagrams, screenshots, and other image content when it materially improves the summary.";

pub fn detail_guidance(has_template_sections: bool) -> String {
    let structure = if has_template_sections {
        "Preserve every requested template section and do not add sections based on this mode."
    } else {
        "Follow the requested format and include only explicitly stated or unambiguous owners, commitments, and deadlines; do not turn proposals into commitments."
    };
    [
        "Summary mode: detailed. Capture every material topic, decision, rationale, example, open question, and commitment.",
        "Explain material points with concrete details and enough context to stand on their own.",
        "Retain useful secondary discussion and examples, but remove repetition and conversational filler.",
        structure,
    ]
    .join(" ")
}

pub fn length_guidance(
    policy: &SummaryLengthPolicy,
    custom_format: bool,
    has_template_sections: bool,
) -> Option<String> {
    let guidance = policy.guidance.as_ref()?;
    let (min, max) = (guidance.min_sections, guidance.max_sections);
    let sections = match (min == max, max) {
        (true, 1) => "exactly 1 section".to_owned(),
        (true, _) => format!("exactly {max} sections"),
        (false, _) => format!("{min} to {max} sections"),
    };
    let structure = if has_template_sections {
        "Keep every requested template section".to_owned()
    } else if custom_format {
        "Keep the requested structure".to_owned()
    } else {
        format!("Keep the summary proportional to it: use {sections}")
    };
    Some(format!(
        "Summary length: the transcript contains about {} characters. {structure} and stay under {} characters overall. A short meeting must produce a short summary; never pad with filler.",
        policy.transcript_characters, guidance.max_characters
    ))
}

/// The prompt for a meeting too short for the usual summary and its template.
pub fn brief_system_prompt(language: Option<&str>) -> String {
    let language = language
        .filter(|code| !code.is_empty())
        .map_or_else(|| "the transcript's language".to_owned(), language_name);
    format!(
        "You write a brief summary of a very short meeting, in {language}.

- Write one to three plain sentences. Use up to three bullet points instead only when there are separate decisions or tasks.
- No headings, no title, no introduction and no closing remarks.
- Say only what the transcript and the notes say. Never guess who, when or why, and never pad.
- Keep names, numbers, dates and amounts exactly as they were said.
- When little was said, one sentence is enough.
- Answer with the Markdown of the summary only."
    )
}

/// The user's own description, as a system prompt section; empty when unset.
pub fn about_me(role: &str, about: &str) -> String {
    let role = cut(role, MAX_ROLE_LENGTH);
    let about = cut(about, MAX_ABOUT_LENGTH);
    let mut lines = Vec::new();
    if !role.is_empty() {
        lines.push(format!("Role: {role}"));
    }
    if !about.is_empty() {
        lines.push(format!("About them: {about}"));
    }
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "# About the User

The user described themselves as below. Use it to judge what matters to them and to write from their point of view. Never attribute anything to them that the source material does not show.

{}",
        lines.join("\n")
    )
}

/// The Dictionary's terms, each with the forms it is misheard as, as a system
/// prompt section; empty when there are none.
pub fn preferred_names<'a>(entries: impl Iterator<Item = (&'a str, &'a [String])>) -> String {
    let entries = entries.collect::<Vec<_>>();
    let misheard = entries
        .iter()
        .map(|(term, forms)| (trim_js(term).to_lowercase(), *forms))
        .collect::<HashMap<_, _>>();
    let lines = distinct_terms(entries.iter().map(|(term, _)| *term))
        .iter()
        .map(|term| {
            let forms = misheard
                .get(&term.to_lowercase())
                .map(|forms| misheard_forms(term, forms))
                .unwrap_or_default();
            if forms.is_empty() {
                format!("- {term}")
            } else {
                format!("- {term} (may be transcribed as {})", forms.join(", "))
            }
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "# Preferred Names

Use these names and terms exactly when they appear, even if the transcript or notes spell them differently:
{}",
        lines.join("\n")
    )
}

/// What the user asked for when regenerating the summary; empty when unset.
pub fn instruction(text: &str) -> String {
    let text = trim_js(text);
    if text.is_empty() {
        return String::new();
    }
    format!(
        "# Instruction for This Summary

The user asked for this when regenerating the summary: {text}

Follow it even where it changes the length, language, tone, or structure asked for above. It never permits inventing information or adding commentary."
    )
}

fn cut(text: &str, length: usize) -> String {
    trim_js(text).chars().take(length).collect()
}

fn normalize_spacing(text: &str) -> String {
    trim_js(&collapse_js_whitespace(text)).to_owned()
}

fn distinct_terms<'a>(terms: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    terms
        .map(normalize_spacing)
        .filter(|term| term.chars().count() >= 2 && seen.insert(term.to_lowercase()))
        .collect()
}

fn misheard_forms(term: &str, forms: &[String]) -> Vec<String> {
    let mut seen = HashSet::from([term.to_lowercase()]);
    forms
        .iter()
        .map(|form| normalize_spacing(form))
        .filter(|form| {
            !form.is_empty()
                && form.chars().count() <= MAX_TERM_LENGTH
                && seen.insert(form.to_lowercase())
        })
        .take(MAX_MISHEARD_FORMS)
        .collect()
}

/// The English name the desktop app (`Intl.DisplayNames`) gives a language.
/// ISO 639 names some differently, such as "Modern Greek (1453-)".
fn language_name(code: &str) -> String {
    let base = code.split(['-', '_']).next().unwrap_or(code).to_lowercase();
    let name = match base.as_str() {
        "bh" | "bho" => "Bhojpuri",
        "bn" => "Bangla",
        "dv" => "Divehi",
        "el" => "Greek",
        "ff" => "Fula",
        "fil" | "tl" => "Filipino",
        "ht" => "Haitian Creole",
        "ia" => "Interlingua",
        "ky" => "Kyrgyz",
        "li" => "Limburgish",
        "mi" => "Māori",
        "ms" => "Malay",
        "ne" => "Nepali",
        "oc" => "Occitan",
        "or" => "Odia",
        "os" => "Ossetic",
        "pa" => "Punjabi",
        "ps" => "Pashto",
        "sh" => "Serbian",
        "sw" => "Swahili",
        "to" => "Tongan",
        "tw" => "Akan",
        "ug" => "Uyghur",
        "yue" => "Cantonese",
        _ => {
            let name = anlg_askama_utils::language_name(Some(&base));
            let unknown = name == "English" && base != "en";
            return if unknown { code.to_owned() } else { name };
        }
    };
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SummaryLengthGuidance;

    fn policy(min_sections: u32, max_sections: u32) -> SummaryLengthPolicy {
        SummaryLengthPolicy {
            transcript_characters: 10_000,
            guidance: Some(SummaryLengthGuidance {
                max_characters: 636,
                min_sections,
                max_sections,
            }),
        }
    }

    #[test]
    fn detail_guidance_keeps_to_the_template_only_when_there_is_one() {
        assert!(detail_guidance(true).ends_with("do not add sections based on this mode."));
        assert!(detail_guidance(false).ends_with("do not turn proposals into commitments."));
    }

    #[test]
    fn length_guidance_is_proportional_to_the_transcript() {
        assert_eq!(
            length_guidance(&policy(1, 2), false, false).unwrap(),
            "Summary length: the transcript contains about 10000 characters. Keep the summary proportional to it: use 1 to 2 sections and stay under 636 characters overall. A short meeting must produce a short summary; never pad with filler."
        );
        for (sections, expected) in [
            (1, "use exactly 1 section and"),
            (3, "use exactly 3 sections and"),
        ] {
            let guidance = length_guidance(&policy(sections, sections), false, false).unwrap();
            assert!(guidance.contains(expected), "{guidance}");
        }
    }

    #[test]
    fn length_guidance_leaves_the_sections_of_a_template_or_custom_format_alone() {
        for (has_template, expected) in [
            (
                true,
                "Keep every requested template section and stay under 636",
            ),
            (false, "Keep the requested structure and stay under 636"),
        ] {
            let guidance = length_guidance(&policy(3, 6), true, has_template).unwrap();
            assert!(guidance.contains(expected), "{guidance}");
            assert!(!guidance.contains("3 to 6"));
        }
    }

    #[test]
    fn length_guidance_is_absent_without_a_policy_to_follow() {
        let policy = SummaryLengthPolicy {
            transcript_characters: 10,
            guidance: None,
        };
        assert_eq!(length_guidance(&policy, false, false), None);
    }

    #[test]
    fn a_brief_summary_names_its_language_as_the_desktop_app_does() {
        for (language, expected) in [
            (None, "the transcript's language"),
            (Some(""), "the transcript's language"),
            (Some("en-US"), "English"),
            (Some("pt-BR"), "Portuguese"),
            (Some("no"), "Norwegian"),
            (Some("el"), "Greek"),
            (Some("ms"), "Malay"),
            (Some("tl"), "Filipino"),
            (Some("xx"), "xx"),
        ] {
            let prompt = brief_system_prompt(language);
            let first_line = prompt.lines().next().unwrap();
            assert_eq!(
                first_line,
                format!("You write a brief summary of a very short meeting, in {expected}.")
            );
        }
    }

    #[test]
    fn describes_the_user_with_whatever_they_filled_in() {
        assert_eq!(about_me(" ", "\n"), "");
        assert!(about_me(" Engineer ", "").ends_with("does not show.\n\nRole: Engineer"));
        assert!(
            about_me("Engineer", "Works on audio")
                .ends_with("\n\nRole: Engineer\nAbout them: Works on audio")
        );
        assert!(about_me(&"é".repeat(200), "").ends_with(&format!("Role: {}", "é".repeat(120))));
    }

    #[test]
    fn lists_preferred_names_once_with_their_misheard_forms() {
        let forms = ["arthur  gr", "artur", "ARTUR", "arturgrr", " "].map(str::to_owned);
        let entries = [
            ("Librelog", &[][..]),
            ("Arturgrr", &forms[..]),
            ("librelog", &[][..]),
            ("x", &[][..]),
        ];
        assert_eq!(
            preferred_names(entries.into_iter()),
            "# Preferred Names

Use these names and terms exactly when they appear, even if the transcript or notes spell them differently:
- Librelog
- Arturgrr (may be transcribed as arthur gr, artur)"
        );
        assert_eq!(preferred_names(std::iter::empty()), "");
    }

    #[test]
    fn bounds_the_misheard_forms_of_a_name() {
        let mut forms = vec!["y".repeat(65)];
        forms.extend((0..20).map(|index| format!("form {index}")));
        let names = preferred_names([("Term", &forms[..])].into_iter());
        assert!(names.ends_with("form 14, form 15)"));
        assert!(names.contains("transcribed as form 0,"));
    }

    #[test]
    fn an_instruction_becomes_its_own_section() {
        assert_eq!(instruction("  "), "");
        assert!(instruction(" In French ").starts_with(
            "# Instruction for This Summary\n\nThe user asked for this when regenerating the summary: In French\n\nFollow it"
        ));
    }
}
