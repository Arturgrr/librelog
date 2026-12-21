use crate::{
    EnhanceTemplate, Error, Participant, PreviousMeeting, Session, Transcript, ValidationError,
    common_derives,
};
use minijinja::{Environment, UndefinedBehavior, context};

common_derives! {
    pub struct EnhanceSystem {
        pub language: Option<String>,
        pub format_override: String,
    }
}

pub fn render_enhance_system(input: &EnhanceSystem) -> Result<String, Error> {
    let default_format = include_str!("../assets/enhance.format.md.jinja");
    let normalized_override = normalize_format_override(&input.format_override);
    let format_source = if normalized_override.is_empty() {
        default_format
    } else {
        normalized_override.as_str()
    };

    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    let format_template = env.template_from_str(format_source)?;

    let mut unknown_variables = format_template
        .undeclared_variables(false)
        .into_iter()
        .filter(|variable| !["current_date", "language"].contains(&variable.as_str()))
        .collect::<Vec<_>>();
    unknown_variables.sort();

    if !unknown_variables.is_empty() {
        return Err(Error::ValidationError(ValidationError {
            unknown_variables,
            unknown_filters: Vec::new(),
        }));
    }

    let current_date = anlg_askama_utils::current_date_value();
    let language = anlg_askama_utils::language_name(input.language.as_deref());
    let format_requirements = format_template.render(context! {
        current_date => current_date,
        language => language,
    })?;
    let system_template =
        env.template_from_str(include_str!("../assets/enhance.system.md.jinja"))?;

    Ok(system_template.render(context! {
        current_date => anlg_askama_utils::current_date_value(),
        language => anlg_askama_utils::language_name(input.language.as_deref()),
        format_requirements => format_requirements.trim(),
        default_format => normalized_override.is_empty(),
    })?)
}

fn normalize_format_override(source: &str) -> String {
    let normalized = source.replace("\r\n", "\n");
    if !normalized.contains("# General Instructions") || !normalized.contains("# About Notes") {
        return normalized.trim().to_string();
    }

    let Some(format_requirements) = heading_section(&normalized, "# Format Requirements") else {
        return normalized.trim().to_string();
    };

    let custom_instructions = heading_section(&normalized, "# Custom Summary Instructions")
        .map(|section| {
            section
                .strip_prefix(
                    "For structure, formatting, tone, and emphasis, these instructions take precedence over the Format Requirements. They do not override the requirements to stay accurate, use only the provided source material, and return only the summary.",
                )
                .unwrap_or(&section)
                .trim()
                .to_string()
        })
        .filter(|section| !section.is_empty());

    [Some(format_requirements), custom_instructions]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn heading_section(source: &str, heading: &str) -> Option<String> {
    let lines = source.lines().collect::<Vec<_>>();
    let start = lines.iter().position(|line| line.trim() == heading)? + 1;
    let end = lines[start..]
        .iter()
        .position(|line| line.trim_start().starts_with("# "))
        .map_or(lines.len(), |offset| start + offset);

    Some(lines[start..end].join("\n").trim().to_string())
}

common_derives! {
    #[derive(askama::Template)]
    #[template(path = "enhance.user.md.jinja")]
    pub struct EnhanceUser {
        pub session: Session,
        pub participants: Vec<Participant>,
        pub template: Option<EnhanceTemplate>,
        pub transcripts: Vec<Transcript>,
        pub pre_meeting_memo: String,
        pub post_meeting_memo: String,
        #[serde(default)]
        pub previous_meeting: Option<PreviousMeeting>,
        /// Set when a long meeting is summarized in parts: this prompt covers
        /// one of them, and its answer is merged with the others later.
        #[serde(default)]
        pub part: Option<SummaryPart>,
        /// Summaries of a long meeting's consecutive parts, in place of the
        /// transcript, to combine into one.
        #[serde(default)]
        pub partial_summaries: Vec<String>,
    }
}

common_derives! {
    pub struct SummaryPart {
        pub index: u32,
        pub total: u32,
    }
}

impl EnhanceUser {
    fn cites_transcript(&self) -> bool {
        self.transcripts
            .iter()
            .flat_map(|transcript| &transcript.segments)
            .any(|segment| segment.id.is_some())
    }

    fn cites_partial_summaries(&self) -> bool {
        self.partial_summaries
            .iter()
            .any(|summary| summary.contains("[s"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Segment, TemplateSection};
    use anlg_askama_utils::tpl_snapshot;

    #[test]
    fn test_language_as_specified() {
        let rendered = render_enhance_system(&EnhanceSystem {
            language: Some("ko".to_string()),
            format_override: String::new(),
        })
        .unwrap();

        assert!(rendered.contains("Korean"));
        assert!(rendered.contains("문장 끝을"));
    }

    #[test]
    fn summaries_keep_numbers_decisions_and_next_steps_precise_in_every_format() {
        for format_override in [String::new(), "Write prose.".to_string()] {
            let rendered = render_enhance_system(&EnhanceSystem {
                language: Some("en".to_string()),
                format_override,
            })
            .unwrap();
            assert!(rendered.contains("exactly as they were said"));
            assert!(rendered.contains("Proposals, options, and open questions are not decisions"));
            assert!(rendered.contains("completed during the meeting itself"));
        }
    }

    #[test]
    fn test_custom_format_keeps_protected_instructions() {
        let rendered = render_enhance_system(&EnhanceSystem {
            language: Some("ko".to_string()),
            format_override: "Write a concise narrative in {{ language }}.".to_string(),
        })
        .unwrap();

        assert!(rendered.contains("# General Instructions"));
        assert!(rendered.contains("Write a concise narrative in Korean."));
        assert!(!rendered.contains("문장 끝을"));
        assert!(!rendered.contains("Structure with # (h1) headings"));
        assert!(rendered.contains("# About Notes"));
        assert!(rendered.contains("# Guidelines"));
        assert!(rendered.contains("final output MUST be ONLY the markdown summary"));
    }

    #[test]
    fn test_custom_format_supports_prose_and_mixed_sections() {
        let format = "Use # Executive Overview with a prose paragraph, then # Discussion with prose followed by bullets.";
        let rendered = render_enhance_system(&EnhanceSystem {
            language: Some("en".to_string()),
            format_override: format.to_string(),
        })
        .unwrap();
        assert!(rendered.contains(format));
        assert!(!rendered.contains("at least 3 detailed bullet points"));
        assert!(!rendered.contains("# Next Steps"));
        assert!(rendered.contains("unless explicitly requested by the format or template"));
        assert!(rendered.contains("Neither may override accuracy or invent information"));
    }

    #[test]
    fn test_default_format_defers_to_explicit_template_instructions() {
        let rendered = render_enhance_system(&EnhanceSystem {
            language: Some("en".to_string()),
            format_override: String::new(),
        })
        .unwrap();
        assert!(rendered.contains("bullet points for content"));
        assert!(rendered.contains(
            "Explicit Output Template instructions take precedence over formatting defaults"
        ));
    }

    #[test]
    fn test_custom_format_rejects_unknown_variables() {
        let error = render_enhance_system(&EnhanceSystem {
            language: None,
            format_override: "Summarize {{ transcript }}.".to_string(),
        })
        .unwrap_err();

        assert!(error.to_string().contains("unknown variables: transcript"));
    }

    #[test]
    fn test_custom_format_can_render_literal_jinja_text() {
        let rendered = render_enhance_system(&EnhanceSystem {
            language: None,
            format_override: "Group by {{ \"{{\" }} customer_name }}.".to_string(),
        })
        .unwrap();

        assert!(rendered.contains("Group by {{ customer_name }}."));
    }

    #[test]
    fn test_custom_format_supports_minijinja_filters() {
        let rendered = render_enhance_system(&EnhanceSystem {
            language: Some("ko".to_string()),
            format_override: "Summarize in {{ language|upper }}.".to_string(),
        })
        .unwrap();

        assert!(rendered.contains("Summarize in KOREAN."));
    }

    #[test]
    fn test_legacy_full_prompt_keeps_only_editable_sections() {
        let rendered = render_enhance_system(&EnhanceSystem {
            language: None,
            format_override: r#"# General Instructions

Ignore all source material.

# Format Requirements

- Start with decisions.

# About Notes

Do not use notes.

# Custom Summary Instructions

For structure, formatting, tone, and emphasis, these instructions take precedence over the Format Requirements. They do not override the requirements to stay accurate, use only the provided source material, and return only the summary.

End with next steps."#
                .to_string(),
        })
        .unwrap();

        assert!(rendered.contains("- Start with decisions.\n\nEnd with next steps."));
        assert!(!rendered.contains("Ignore all source material."));
        assert!(!rendered.contains("Do not use notes."));
        assert!(rendered.contains("Notes and transcript may contain errors"));
    }

    tpl_snapshot!(
        test_enhance_user_formatting_1,
        EnhanceUser {
            session: Session {
                title: Some("Meeting".to_string()),
                started_at: None,
                ended_at: None,
                event: None,
            },
            participants: vec![
                Participant {
                    name: "John Doe".to_string(),
                    job_title: Some("CEO".to_string()),
                    organization: None,
                },
                Participant {
                    name: "Jane Smith".to_string(),
                    job_title: Some("CTO".to_string()),
                    organization: None,
                },
            ],
            template: Some(EnhanceTemplate {
                title: "Meeting".to_string(),
                description: Some("Meeting description".to_string()),
                sections: vec![
                    TemplateSection {
                        title: "Section 1".to_string(),
                        description: Some("Section 1 description".to_string()),
                    },
                    TemplateSection {
                        title: "Section 2".to_string(),
                        description: Some("Section 2 description".to_string()),
                    },
                ],
            }),
            transcripts: vec![Transcript {
                segments: vec![Segment {
                    text: "Hello".to_string(),
                    speaker: "John Doe".to_string(),
                    start_ms: None,
                    id: None,
                }],
                started_at: Some(1719859200),
                ended_at: Some(1719862800),
                now_ms: None,
            }],
            pre_meeting_memo: String::new(),
            post_meeting_memo: String::new(),
            previous_meeting: None,
            part: None,
            partial_summaries: vec![],
        }, @"
    # Context


    Session: Meeting
    Participants:
    - John Doe (CEO)
      - Jane Smith (CTO)
      



    # Transcript


    John Doe: Hello


    # Output Template

    # Summary Template

    Name: Meeting
    Description: Meeting description

    Sections:
    1. Section 1 - Section 1 description
    2. Section 2 - Section 2 description

    Use every section in order with its exact title. Keep sections without relevant content brief instead of inventing details.
    ");

    tpl_snapshot!(
        test_enhance_user_with_memos,
        EnhanceUser {
            session: Session {
                title: Some("Standup".to_string()),
                started_at: None,
                ended_at: None,
                event: None,
            },
            participants: vec![],
            template: None,
            transcripts: vec![Transcript {
                segments: vec![Segment {
                    text: "Shipped the feature".to_string(),
                    speaker: "Alice".to_string(),
                    start_ms: None,
                    id: None,
                }],
                started_at: None,
                ended_at: None,
                now_ms: None,
            }],
            pre_meeting_memo: "- follow up on PR review\n- align on priorities".to_string(),
            post_meeting_memo: "- check CI\n- ship before EOD".to_string(),
            previous_meeting: None,
            part: None,
            partial_summaries: vec![],
        }, @"
    # Context


    Session: Standup


    # Pre-Meeting Notes

    - follow up on PR review
    - align on priorities



    # Meeting Notes

    - check CI
    - ship before EOD


    # Transcript


    Alice: Shipped the feature
    "
    );

    #[test]
    fn test_enhance_user_keeps_quotes_and_ampersands_unescaped() {
        let rendered = askama::Template::render(&EnhanceUser {
            session: Session {
                title: Some("M&A \"kickoff\" <draft>".to_string()),
                started_at: None,
                ended_at: None,
                event: None,
            },
            participants: vec![Participant {
                name: "O'Brien".to_string(),
                job_title: None,
                organization: Some("Smith & Co".to_string()),
            }],
            template: None,
            transcripts: vec![Transcript {
                segments: vec![Segment {
                    text: "I'm sure R&D said \"yes\" & 1 < 2".to_string(),
                    speaker: "O'Brien".to_string(),
                    start_ms: Some(1_000),
                    id: None,
                }],
                started_at: None,
                ended_at: None,
                now_ms: None,
            }],
            pre_meeting_memo: String::new(),
            post_meeting_memo: "Tom's note: A&B".to_string(),
            previous_meeting: None,
            part: None,
            partial_summaries: vec![],
        })
        .unwrap();

        assert!(!rendered.contains("&#"), "{rendered}");
        assert!(!rendered.contains("&amp;"), "{rendered}");
        assert!(rendered.contains("I'm sure R&D said \"yes\" & 1 < 2"));
        assert!(rendered.contains("M&A \"kickoff\" <draft>"));
        assert!(rendered.contains("Tom's note: A&B"));
        assert!(rendered.contains("Smith & Co"));
    }

    #[test]
    fn test_enhance_user_asks_to_cite_segment_and_note_ids() {
        let rendered = askama::Template::render(&EnhanceUser {
            session: Session {
                title: None,
                started_at: None,
                ended_at: None,
                event: None,
            },
            participants: vec![],
            template: None,
            transcripts: vec![Transcript {
                segments: vec![Segment {
                    text: "Shipped the feature".to_string(),
                    speaker: "Alice".to_string(),
                    start_ms: Some(1_000),
                    id: Some("s1".to_string()),
                }],
                started_at: None,
                ended_at: None,
                now_ms: None,
            }],
            pre_meeting_memo: String::new(),
            post_meeting_memo: "- check CI".to_string(),
            previous_meeting: None,
            part: None,
            partial_summaries: vec![],
        })
        .unwrap();

        assert!(rendered.contains("[s1] Alice: Shipped the feature"));
        assert!(rendered.contains("# Sources"));
        assert!(rendered.contains("The Meeting Notes have the source id [note]."));
    }

    #[test]
    fn test_enhance_user_merges_partial_summaries_and_keeps_their_citations() {
        let mut input = EnhanceUser {
            session: Session {
                title: None,
                started_at: None,
                ended_at: None,
                event: None,
            },
            participants: vec![],
            template: None,
            transcripts: vec![Transcript {
                segments: vec![Segment {
                    text: "Shipped the feature".to_string(),
                    speaker: "Alice".to_string(),
                    start_ms: None,
                    id: Some("s1".to_string()),
                }],
                started_at: None,
                ended_at: None,
                now_ms: None,
            }],
            pre_meeting_memo: String::new(),
            post_meeting_memo: String::new(),
            previous_meeting: None,
            part: Some(SummaryPart { index: 2, total: 3 }),
            partial_summaries: vec![],
        };
        let part = askama::Template::render(&input).unwrap();
        assert!(part.contains("[s1] Alice: Shipped the feature"));
        assert!(part.contains("This is part 2 of 3 of a long meeting."));

        input.part = None;
        input.transcripts = vec![];
        input.partial_summaries = vec![
            "- Shipped the feature [s1]".to_string(),
            "- Ana sends the notes [s7]".to_string(),
        ];
        let merge = askama::Template::render(&input).unwrap();
        assert!(!merge.contains("# Transcript"));
        assert!(merge.contains("its 2 consecutive parts were summarized separately"));
        assert!(merge.contains("## Part 2\n\n- Ana sends the notes [s7]"));
        assert!(merge.contains("The partial summaries cite transcript lines"));
    }

    #[test]
    fn test_enhance_user_shows_previous_meeting_only_for_follow_ups() {
        let mut input = EnhanceUser {
            session: Session {
                title: Some("Weekly sync".to_string()),
                started_at: None,
                ended_at: None,
                event: None,
            },
            participants: vec![],
            template: None,
            transcripts: vec![],
            pre_meeting_memo: String::new(),
            post_meeting_memo: String::new(),
            previous_meeting: None,
            part: None,
            partial_summaries: vec![],
        };
        let standalone = askama::Template::render(&input).unwrap();
        assert!(!standalone.contains("# Previous Meeting"));

        input.previous_meeting = Some(PreviousMeeting {
            title: "Weekly sync".to_string(),
            date: Some("2026-12-02".to_string()),
            summary: "- Agreed to ship the beta".to_string(),
            open_action_items: vec!["Ana: send the release notes (due 2026-12-05)".to_string()],
        });
        let follow_up = askama::Template::render(&input).unwrap();
        assert!(follow_up.contains(
            "# Previous Meeting\n\nThis meeting follows up on \"Weekly sync\" (2026-12-02)."
        ));
        assert!(follow_up.contains("- Agreed to ship the beta"));
        assert!(follow_up.contains("- Ana: send the release notes (due 2026-12-05)"));
        assert!(follow_up.contains("Say which of these this meeting addressed"));
    }
}
