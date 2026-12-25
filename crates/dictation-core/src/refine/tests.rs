use super::*;
use crate::style::DictationStyle;

const OPERATION: &str = "op-1";
const NOW: u64 = 1_700_000_000_000;

fn request(text: &str) -> RefineRequest {
    RefineRequest {
        operation_id: OPERATION.into(),
        now_ms: NOW,
        text: text.into(),
        selection: None,
        policy: Some(TextPolicy {
            cleanup: true,
            voice_edit: true,
            neutral: false,
            skip_ai_below_words: 0,
        }),
        model_ready: true,
        terms: vec![],
        replacements: vec![],
        vocabulary: vec![],
        instructions: None,
        before: None,
        context: None,
        spoken: None,
        deadline_ms: None,
        voice_prompt: None,
        style: None,
        stop_phrase: None,
        assistant_name: None,
        extra_context: None,
        fuzzy: FuzzySensitivity::Off,
        prompt: None,
    }
}

fn ask(request: RefineRequest) -> (ModelCall, PendingRefinement) {
    match prepare_refinement(request) {
        RefinePlan::Ask { call, pending } => (call, pending),
        RefinePlan::Done { outcome } => panic!("expected a model call, got {outcome:?}"),
    }
}

fn done(request: RefineRequest) -> RefineOutcome {
    match prepare_refinement(request) {
        RefinePlan::Done { outcome } => outcome,
        RefinePlan::Ask { .. } => panic!("expected no model call"),
    }
}

/// The outcome of a cleanup whose model replied `reply`.
fn cleaned(request: RefineRequest, reply: &str) -> RefineOutcome {
    let (_, pending) = ask(request);
    resolve_refinement(pending, ModelReply::Text { text: reply.into() })
}

fn kept(text: &str) -> RefineOutcome {
    RefineOutcome::Cleaned { text: text.into() }
}

fn raw(text: &str, reason: RefineReason) -> RefineOutcome {
    RefineOutcome::Raw {
        text: text.into(),
        reason,
    }
}

fn snapshot(operation_id: &str, captured_at_ms: u64) -> ContextSnapshot {
    ContextSnapshot {
        operation_id: operation_id.into(),
        captured_at_ms,
        before: Some("We can ship it tomorrow.".into()),
        screen: Some("Slack — #launch\n\nPriya: Is Supabase still down?".into()),
        terms: vec!["Supabase".into()],
    }
}

#[test]
fn makes_no_model_call_unless_the_person_chose_it_and_never_types_an_instruction_over_a_selection()
{
    let replacements = vec![Replacement {
        from: "work mail".into(),
        to: "john@fastrepl.com".into(),
    }];
    let off = RefineRequest {
        policy: Some(TextPolicy::default()),
        replacements: replacements.clone(),
        ..request("send it to work mail")
    };
    assert_eq!(
        done(off.clone()),
        raw("send it to john@fastrepl.com", RefineReason::CleanupOff)
    );
    assert_eq!(
        done(RefineRequest {
            policy: None,
            ..off.clone()
        }),
        raw(
            "send it to john@fastrepl.com",
            RefineReason::PolicyUnreadable
        )
    );
    assert_eq!(
        done(RefineRequest {
            model_ready: false,
            policy: request("").policy,
            ..off.clone()
        }),
        raw("send it to john@fastrepl.com", RefineReason::NoModel)
    );
    let edit = RefineRequest {
        selection: Some("A long line.".into()),
        ..request("make it shorter")
    };
    for (changed, reason) in [
        (
            RefineRequest {
                policy: None,
                ..edit.clone()
            },
            RefineReason::PolicyUnreadable,
        ),
        (
            RefineRequest {
                policy: Some(TextPolicy {
                    cleanup: true,
                    voice_edit: false,
                    neutral: false,
                    skip_ai_below_words: 0,
                }),
                ..edit.clone()
            },
            RefineReason::VoiceEditOff,
        ),
        (
            RefineRequest {
                model_ready: false,
                ..edit.clone()
            },
            RefineReason::NoModel,
        ),
        (
            RefineRequest {
                selection: Some("x".repeat(MAX_SELECTION_LENGTH + 1)),
                ..edit.clone()
            },
            RefineReason::TooLong,
        ),
    ] {
        assert_eq!(done(changed), RefineOutcome::EditFailed { reason });
    }
    assert_eq!(done(request("   ")), RefineOutcome::Empty);
}

#[test]
fn types_the_raw_words_when_cleanup_times_out_fails_or_misbehaves_but_nothing_when_cancelled() {
    let replacements = vec![Replacement {
        from: "my website".into(),
        to: "https://johnjeong.com".into(),
    }];
    let (call, pending) = ask(RefineRequest {
        replacements,
        ..request("um check my website")
    });
    assert_eq!(call.deadline_ms, CLEANUP_DEADLINE_MS);
    let resolve = |reply| resolve_refinement(pending.clone(), reply);
    let fallback = |reason| raw("um check https://johnjeong.com", reason);
    assert_eq!(
        resolve(ModelReply::TimedOut),
        fallback(RefineReason::TimedOut)
    );
    assert_eq!(resolve(ModelReply::Failed), fallback(RefineReason::Failed));
    assert_eq!(resolve(ModelReply::Cancelled), RefineOutcome::Cancelled);
    assert_eq!(
        resolve(ModelReply::Text {
            text: "Check my website.".into()
        }),
        kept("Check https://johnjeong.com.")
    );
    for (reply, reason) in [
        ("   ", RefineReason::EmptyReply),
        ("<think>the user wants", RefineReason::Malformed),
        (
            "<instruction>check my website</instruction>",
            RefineReason::Malformed,
        ),
    ] {
        assert_eq!(
            resolve(ModelReply::Text { text: reply.into() }),
            fallback(reason)
        );
    }
    assert_eq!(
        resolve(ModelReply::Text {
            text: "<think>clean it</think>Check my website.".into()
        }),
        kept("Check https://johnjeong.com.")
    );
}

#[test]
fn names_misheard_spellings_in_the_prompt_and_corrects_them_in_what_is_typed() {
    let vocabulary = vec![VocabularyEntry {
        term: "Arturgrr".into(),
        sounds_like: vec!["arthur gr".into(), "artur gr".into()],
    }];
    let dictation = RefineRequest {
        terms: vec!["Arturgrr".into()],
        vocabulary: vocabulary.clone(),
        ..request("ask arthur gr")
    };
    let (call, pending) = ask(dictation.clone());
    assert!(call.system.contains("Terms to spell exactly: Arturgrr"));
    assert!(
        call.system
            .contains("Arturgrr (may be transcribed as arthur gr, artur gr)")
    );
    assert_eq!(
        resolve_refinement(
            pending,
            ModelReply::Text {
                text: "Ask Artur gr.".into()
            }
        ),
        kept("Ask Arturgrr.")
    );
    assert_eq!(
        done(RefineRequest {
            policy: Some(TextPolicy::default()),
            ..dictation
        }),
        raw("ask Arturgrr", RefineReason::CleanupOff)
    );
    let (edit, _) = ask(RefineRequest {
        selection: Some("Hi.".into()),
        vocabulary,
        ..request("add arthur gr")
    });
    assert!(edit.system.contains("may be transcribed as arthur gr"));
    let (plain, _) = ask(request("ask arthur gr"));
    assert!(!plain.system.contains("may be transcribed as"));
}

#[test]
fn waits_the_persons_cleanup_deadline_within_bounds_and_never_cuts_an_edit_short() {
    let cleanup = |deadline_ms| {
        ask(RefineRequest {
            deadline_ms,
            ..request("um check my website")
        })
        .0
        .deadline_ms
    };
    assert_eq!(cleanup(Some(3_000)), 3_000);
    assert_eq!(cleanup(Some(20_000)), 20_000);
    assert_eq!(cleanup(Some(0)), MIN_CLEANUP_DEADLINE_MS);
    assert_eq!(cleanup(Some(u32::MAX)), MAX_CLEANUP_DEADLINE_MS);

    let edit = |deadline_ms| {
        ask(RefineRequest {
            selection: Some("Long sentence here.".into()),
            deadline_ms,
            ..request("shorten it")
        })
        .0
        .deadline_ms
    };
    assert_eq!(edit(Some(3_000)), EDIT_DEADLINE_MS);
    assert_eq!(edit(Some(20_000)), 20_000);

    // The raw words are still typed when that deadline passes.
    let (_, pending) = ask(RefineRequest {
        deadline_ms: Some(3_000),
        ..request("um check my website")
    });
    assert_eq!(
        resolve_refinement(pending, ModelReply::TimedOut),
        raw("um check my website", RefineReason::TimedOut)
    );
}

#[test]
fn keeps_an_edit_only_from_a_result_and_never_falls_back_to_the_spoken_words() {
    let (call, pending) = ask(RefineRequest {
        selection: Some("  Long sentence here. ".into()),
        ..request("shorten it")
    });
    assert_eq!(call.deadline_ms, EDIT_DEADLINE_MS);
    assert!(
        call.prompt
            .starts_with("<selection>\n  Long sentence here. \n</selection>")
    );
    let resolve =
        |text: &str| resolve_refinement(pending.clone(), ModelReply::Text { text: text.into() });
    assert_eq!(
        resolve("<result>Short.</result>"),
        RefineOutcome::Edited {
            text: "  Short. ".into()
        }
    );
    assert_eq!(
        resolve("Short."),
        RefineOutcome::EditFailed {
            reason: RefineReason::Malformed
        }
    );
    assert_eq!(
        resolve("<result> </result>"),
        RefineOutcome::EditFailed {
            reason: RefineReason::EmptyReply
        }
    );
    assert_eq!(
        resolve_refinement(pending.clone(), ModelReply::TimedOut),
        RefineOutcome::EditFailed {
            reason: RefineReason::TimedOut
        }
    );
    assert_eq!(
        resolve_refinement(pending, ModelReply::Cancelled),
        RefineOutcome::Cancelled
    );
}

#[test]
fn rejects_replies_that_answer_summarize_loop_or_repeat_the_text_before_the_caret() {
    let ramble = "um so like the thing is, the the build is, like, really slow, it's slow because, um, the cache, the cache is cold every single time, you know";
    let fluent = "The build is really slow because the cache is cold every single time.";
    assert_eq!(cleaned(request(ramble), fluent), kept(fluent));
    assert_eq!(
        cleaned(request(ramble), "The build is slow."),
        raw(ramble, RefineReason::Dropped)
    );

    let question = "what time does the pharmacy close";
    let answer = "Most pharmacies close around 9 PM on weekdays, but hours vary by location, so check the store's page before you go.";
    assert_eq!(
        cleaned(request(question), answer),
        raw(question, RefineReason::Answered)
    );

    let said = "we should send the report to Mina before the meeting tomorrow morning okay";
    assert_eq!(
        cleaned(
            request(said),
            "Send the report, send the report, send the report."
        ),
        raw(said, RefineReason::Repetition)
    );
    // Repetition the speaker said is theirs to keep.
    let cheer = "go team go team go team let's win this one tonight";
    assert_eq!(
        cleaned(
            request(cheer),
            "Go team, go team, go team! Let's win this one tonight."
        ),
        kept("Go team, go team, go team! Let's win this one tonight.")
    );

    let before = Some("Thanks for sending the quarterly numbers over.".to_owned());
    let continued = RefineRequest {
        before: before.clone(),
        ..request("i'll review them tonight")
    };
    assert_eq!(
        cleaned(
            continued.clone(),
            "Thanks for sending the quarterly numbers over. I'll review them tonight."
        ),
        raw("i'll review them tonight", RefineReason::RepeatsBefore)
    );
    assert_eq!(
        cleaned(continued, "I'll review them tonight."),
        kept("I'll review them tonight.")
    );
}

#[test]
fn allows_shorter_replies_for_marked_corrections_written_forms_and_spellings() {
    let raw_text = "let's meet on Tuesday, actually no, Wednesday works better for me";
    assert_eq!(
        cleaned(request(raw_text), "<corrected/>Let's meet on Wednesday."),
        kept("Let's meet on Wednesday.")
    );
    assert_eq!(
        cleaned(request(raw_text), "Let's meet on Wednesday."),
        raw(raw_text, RefineReason::Dropped)
    );
    assert_eq!(
        cleaned(request(raw_text), "<corrected/>Wednesday."),
        raw(raw_text, RefineReason::Dropped)
    );

    assert_eq!(cleaned(request("forty two dollars"), "$42"), kept("$42"));
    assert_eq!(
        cleaned(request("ask Jon, J O N"), "Ask Jon."),
        kept("Ask Jon.")
    );
    assert_eq!(
        cleaned(
            request("mina at acme dot io slash pricing"),
            "mina@acme.io/pricing"
        ),
        kept("mina@acme.io/pricing")
    );
    assert_eq!(
        cleaned(request("사십이 달러 보내 줘"), "42달러 보내 줘."),
        kept("42달러 보내 줘.")
    );
}

#[test]
fn joins_the_sentence_before_the_caret_only_when_there_is_one() {
    let with_before = RefineRequest {
        before: Some("We'll stay in.".into()),
        ..request("if it rains, no, if it snows")
    };
    assert_eq!(
        cleaned(with_before.clone(), "<corrected/><join/>if it snows."),
        kept(", if it snows.")
    );
    assert_eq!(
        cleaned(with_before, "<join/><corrected/>if it snows."),
        kept(", if it snows.")
    );
    assert_eq!(
        cleaned(
            request("if it rains, no, if it snows"),
            "<join/><corrected/>if it snows."
        ),
        kept("if it snows.")
    );
}

#[test]
fn writes_the_prompt_in_the_spoken_language_with_the_persons_instructions_last() {
    let (call, _) = ask(RefineRequest {
        terms: vec!["Acme".into()],
        instructions: Some("Never use exclamation marks.".into()),
        context: Some(snapshot(OPERATION, NOW - 1_000)),
        ..request("음 내일 회의 몇 시인지 알려줄게")
    });
    let system = &call.system;
    let rule = system
        .find("Reply in Korean: the transcript is in Korean.")
        .unwrap();
    assert!(rule > system.find("<screen>").unwrap());
    assert!(
        rule > system
            .find("<before>\nWe can ship it tomorrow.\n</before>")
            .unwrap()
    );
    assert!(
        rule > system
            .find("Terms to spell exactly: Acme, Supabase")
            .unwrap()
    );
    assert!(rule < system.find("Never use exclamation marks.").unwrap());
    assert!(system.trim_end().ends_with("</instructions>"));
    assert_eq!(call.prompt, "음 내일 회의 몇 시인지 알려줄게");

    let mixed = ask(request("이거 deploy 하기 전에 QA 돌려 주세요"))
        .0
        .system;
    assert!(mixed.contains(
        "Reply in Korean, and keep every word the transcript has in Latin letters in Latin letters"
    ));
    let han = ask(request("明天上午十点开会")).0.system;
    assert!(han.contains("Reply in the transcript's language, Chinese or Japanese: the transcript is written in Chinese characters."));
    assert!(
        ask(request("明日の会議は十時からです"))
            .0
            .system
            .contains("Reply in Japanese")
    );
    assert!(
        !ask(request("can we move it to nine"))
            .0
            .system
            .contains("Reply in")
    );
    let edit = ask(RefineRequest {
        selection: Some("안녕하세요.".into()),
        ..request("영어로 번역해 줘")
    })
    .0;
    assert!(!edit.system.contains("Reply in Korean"));
}

#[test]
fn uses_context_only_from_its_own_fresh_operation_and_bounds_what_it_sends() {
    let used = |context| {
        ask(RefineRequest {
            context: Some(context),
            ..request("see you then")
        })
        .0
        .system
    };
    assert!(used(snapshot(OPERATION, NOW - 1_000)).contains("<screen>"));
    for stale in [
        snapshot("another-op", NOW - 1_000),
        snapshot(OPERATION, NOW - crate::context::CONTEXT_TTL_MS - 1),
        snapshot(OPERATION, NOW + 1),
    ] {
        let system = used(stale);
        assert!(
            !system.contains("<screen>")
                && !system.contains("<before>")
                && !system.contains("Supabase")
        );
    }
    let oversized = ContextSnapshot {
        before: Some(format!("{}END", "x".repeat(5_000))),
        screen: Some("y".repeat(50_000)),
        ..snapshot(OPERATION, NOW)
    };
    let system = used(oversized);
    assert!(system.contains(&format!(
        "{}END\n</before>",
        "x".repeat(MAX_BEFORE_LENGTH - 3)
    )));
    assert!(!system.contains(&"x".repeat(MAX_BEFORE_LENGTH + 1)));
    assert!(system.contains(&"y".repeat(1_500)) && !system.contains(&"y".repeat(1_703)));
    let (_, pending) = ask(RefineRequest {
        before: Some("Thanks.".into()),
        context: Some(snapshot(OPERATION, NOW)),
        ..request("bye")
    });
    assert_eq!(pending.before.as_deref(), Some("Thanks."));
}

fn spoken() -> Option<SpokenRules> {
    Some(SpokenRules {
        languages: vec!["pt-BR".into()],
        fillers: true,
        formatting: true,
        symbols: true,
        ..Default::default()
    })
}

#[test]
fn spoken_commands_run_before_replacements_and_cleanup_and_without_a_model() {
    let dictation = RefineRequest {
        spoken: spoken(),
        replacements: vec![Replacement {
            from: "Acme".into(),
            to: "ACME".into(),
        }],
        ..request("É... manda pro joao arroba Acme. Nova linha. Valeu")
    };
    let typed = "Manda pro joao @ACME.\nValeu";
    assert_eq!(
        done(RefineRequest {
            policy: Some(TextPolicy::default()),
            ..dictation.clone()
        }),
        raw(typed, RefineReason::CleanupOff)
    );
    assert_eq!(
        done(RefineRequest {
            model_ready: false,
            ..dictation.clone()
        }),
        raw(typed, RefineReason::NoModel)
    );

    let (call, pending) = ask(dictation.clone());
    assert_eq!(call.prompt, "Manda pro joao @Acme.\nValeu");
    assert!(call.system.contains("as spoken commands"));
    assert_eq!(
        resolve_refinement(pending.clone(), ModelReply::TimedOut),
        raw(typed, RefineReason::TimedOut)
    );
    assert_eq!(
        resolve_refinement(
            pending,
            ModelReply::Text {
                text: "Manda pro joao @Acme.\nValeu!".into()
            }
        ),
        kept("Manda pro joao @ACME.\nValeu!")
    );
    let (call, _) = ask(request("Manda pro joao arroba Acme"));
    assert!(!call.system.contains("as spoken commands"));
}

#[test]
fn spoken_commands_leave_an_edit_instruction_as_said_and_a_dictation_of_only_fillers_is_empty() {
    let (call, pending) = ask(RefineRequest {
        spoken: spoken(),
        selection: Some("o texto".into()),
        ..request("hum, coloca abre aspas no começo")
    });
    assert!(call.prompt.contains("hum, coloca abre aspas no começo"));
    assert_eq!(pending.raw, "hum, coloca abre aspas no começo");
    assert_eq!(
        done(RefineRequest {
            spoken: spoken(),
            ..request(" Éé... hã. ")
        }),
        RefineOutcome::Empty
    );
}

fn voice(languages: &[&str]) -> Option<VoicePrompt> {
    Some(VoicePrompt {
        phrase: None,
        languages: languages.iter().map(|tag| (*tag).to_owned()).collect(),
    })
}

fn rewrite_failed(text: &str, reason: RefineReason) -> RefineOutcome {
    RefineOutcome::RewriteFailed {
        text: text.into(),
        reason,
    }
}

#[test]
fn a_spoken_instruction_replaces_cleanup_and_falls_back_to_the_words_before_it() {
    let said = |text: &str| RefineRequest {
        policy: Some(TextPolicy::default()),
        voice_prompt: voice(&["pt-BR"]),
        ..request(text)
    };
    // Cleanup off: the rewrite still asks, with the text and the instruction apart.
    let (call, pending) = ask(said("Entregamos sexta. Reescreva isto, deixe formal."));
    assert_eq!(
        call.prompt,
        "<text>\nEntregamos sexta.\n</text>\n\n<instruction>\ndeixe formal.\n</instruction>"
    );
    assert_eq!(call.deadline_ms, CLEANUP_DEADLINE_MS);
    assert_eq!(
        resolve_refinement(
            pending.clone(),
            ModelReply::Text {
                text: "  Entregaremos o projeto na sexta-feira. ".into()
            }
        ),
        RefineOutcome::Rewritten {
            text: "Entregaremos o projeto na sexta-feira.".into()
        }
    );
    for reply in [
        ModelReply::TimedOut,
        ModelReply::Failed,
        ModelReply::Text { text: " ".into() },
        ModelReply::Text {
            text: "<instruction>deixe formal</instruction>".into(),
        },
    ] {
        assert!(
            matches!(
                resolve_refinement(pending.clone(), reply),
                RefineOutcome::RewriteFailed { text, .. } if text == "Entregamos sexta."
            ),
            "the words before the phrase are typed"
        );
    }
    assert_eq!(
        resolve_refinement(pending, ModelReply::Cancelled),
        RefineOutcome::Cancelled
    );

    // Only an instruction: it is written, and a failure types the whole dictation.
    let (call, pending) = ask(said("Reescreve isso: um e-mail pro Bruno sobre sexta"));
    assert_eq!(
        call.prompt,
        "<instruction>\num e-mail pro Bruno sobre sexta\n</instruction>"
    );
    assert_eq!(
        resolve_refinement(pending, ModelReply::Failed),
        rewrite_failed(
            "Reescreve isso: um e-mail pro Bruno sobre sexta",
            RefineReason::Failed
        )
    );

    // Only the phrase: nothing to ask, nothing typed, even with no model.
    assert_eq!(
        done(RefineRequest {
            model_ready: false,
            ..said("Reescreva isto, obrigado.")
        }),
        RefineOutcome::NothingToRewrite
    );
    // No model: the words before the phrase, with the replacements.
    assert_eq!(
        done(RefineRequest {
            model_ready: false,
            replacements: vec![Replacement {
                from: "sexta".into(),
                to: "sexta-feira".into(),
            }],
            ..said("Entregamos sexta. Reescreva isto, deixe formal.")
        }),
        rewrite_failed("Entregamos sexta-feira.", RefineReason::NoModel)
    );
    // No phrase, or Rewrite by voice off, or a selection to edit: nothing changes.
    assert_eq!(
        done(said("Entregamos sexta.")),
        raw("Entregamos sexta.", RefineReason::CleanupOff)
    );
    let off = RefineRequest {
        voice_prompt: None,
        ..said("Entregamos sexta. Reescreva isto, deixe formal.")
    };
    assert_eq!(
        done(off),
        raw(
            "Entregamos sexta. Reescreva isto, deixe formal.",
            RefineReason::CleanupOff
        )
    );
    let (_, pending) = ask(RefineRequest {
        selection: Some("Entregamos sexta.".into()),
        policy: Some(TextPolicy {
            cleanup: false,
            voice_edit: true,
            neutral: false,
            skip_ai_below_words: 0,
        }),
        ..said("reescreva isto, deixe formal")
    });
    assert_eq!(pending.kind, RefineKind::Edit);
}

#[test]
fn the_style_writes_what_a_dictation_types_after_replacements_and_any_model() {
    let styled = |text: &str| RefineRequest {
        replacements: vec![Replacement {
            from: "librelog".into(),
            to: "Librelog".into(),
        }],
        style: Some(StyleRules {
            style: DictationStyle::Casual,
            languages: vec!["en".into()],
            paragraphs: false,
        }),
        ..request(text)
    };
    assert_eq!(
        done(RefineRequest {
            policy: Some(TextPolicy::default()),
            ..styled("Yeah, I use librelog.")
        }),
        raw("yeah i use Librelog", RefineReason::CleanupOff)
    );
    assert_eq!(
        cleaned(styled("yeah I use librelog"), "Yeah, I use librelog."),
        kept("yeah i use Librelog")
    );
    // A voice edit's replacement is the selection's, never styled.
    let (_, pending) = ask(RefineRequest {
        selection: Some("Hello.".into()),
        ..styled("make it shorter")
    });
    assert_eq!(pending.style, None);
}

#[test]
fn a_style_keeps_the_spelling_of_replacements_and_dictionary_terms_and_never_ends_one_said_alone() {
    let styled = |style, text: &str| RefineRequest {
        policy: Some(TextPolicy::default()),
        replacements: vec![Replacement {
            from: "my website".into(),
            to: "https://johnjeong.com".into(),
        }],
        vocabulary: vec![
            VocabularyEntry {
                term: "Supabase".into(),
                sounds_like: vec![],
            },
            VocabularyEntry {
                term: "iPhone".into(),
                sounds_like: vec!["i phone".into()],
            },
        ],
        style: Some(StyleRules {
            style,
            languages: vec!["en".into()],
            paragraphs: false,
        }),
        ..request(text)
    };
    let typed = |style, text| match done(styled(style, text)) {
        RefineOutcome::Raw { text, .. } => text,
        outcome => panic!("expected the raw words, got {outcome:?}"),
    };
    assert_eq!(
        typed(DictationStyle::Casual, "Supabase is down."),
        "Supabase is down"
    );
    assert_eq!(
        typed(DictationStyle::Polished, "i phone is great. iPhone works"),
        "iPhone is great. iPhone works."
    );
    assert_eq!(
        typed(DictationStyle::Polished, "My website."),
        "https://johnjeong.com"
    );
    assert_eq!(
        typed(DictationStyle::Polished, "see my website, best regards."),
        "See https://johnjeong.com, best regards."
    );
}

#[test]
fn a_dictation_its_stop_phrase_ended_types_and_asks_without_the_phrase() {
    let stopped = |text: &str| RefineRequest {
        stop_phrase: Some(StopPhrase {
            phrase: None,
            languages: vec!["en".into()],
            heard: false,
        }),
        ..request(text)
    };
    let (call, pending) = ask(stopped("We ship Friday. Stop dictation."));
    assert!(!call.prompt.to_lowercase().contains("stop dictation"));
    assert_eq!(pending.raw, "We ship Friday.");
    assert_eq!(done(stopped("Stop dictation.")), RefineOutcome::Empty);
    // A dictation the phrase didn't end keeps its words.
    let (_, pending) = ask(request("We ship Friday. Stop dictation."));
    assert_eq!(pending.raw, "We ship Friday. Stop dictation.");
}

/// Neutral voice runs in place of cleanup, even with cleanup off, and types the transcript when
/// its rewrite changes what was said.
#[test]
fn neutral_voice_replaces_cleanup_and_falls_back_to_the_transcript() {
    let neutral = || RefineRequest {
        policy: Some(TextPolicy {
            cleanup: false,
            voice_edit: false,
            neutral: true,
            skip_ai_below_words: 0,
        }),
        ..request("so um we should totally ship it on friday")
    };
    let (call, pending) = ask(neutral());
    assert_eq!(pending.kind, RefineKind::Neutral);
    assert!(call.system.contains("neutral wording"));
    assert_eq!(
        resolve_refinement(
            pending.clone(),
            ModelReply::Text {
                text: "We should ship it on Friday.".into()
            }
        ),
        kept("We should ship it on Friday.")
    );
    assert_eq!(
        resolve_refinement(
            pending,
            ModelReply::Text {
                text: "We should not ship it on Friday.".into()
            }
        ),
        raw(
            "so um we should totally ship it on friday",
            RefineReason::Changed
        )
    );
    assert_eq!(
        done(RefineRequest {
            model_ready: false,
            ..neutral()
        }),
        raw(
            "so um we should totally ship it on friday",
            RefineReason::NoModel
        )
    );
}

#[test]
fn a_dictation_shorter_than_the_persons_limit_skips_the_model_but_a_rewrite_never_does() {
    let short = |text: &str| RefineRequest {
        policy: Some(TextPolicy {
            cleanup: true,
            voice_edit: false,
            neutral: false,
            skip_ai_below_words: 4,
        }),
        ..request(text)
    };
    assert_eq!(
        done(short("sounds good")),
        raw("sounds good", RefineReason::TooShort)
    );
    ask(short("sounds good to me then"));
    ask(RefineRequest {
        voice_prompt: voice(&["en"]),
        ..short("ok rewrite this")
    });
}

#[test]
fn shares_the_clipboard_selection_and_recent_dictations_only_with_cleanup_and_rewrites() {
    let extra = Some(ExtraContext {
        clipboard: Some("Invoice INV-2207 for Northwind".into()),
        selection: Some("the old title".into()),
        recent: vec!["First note about Kestrel.".into(), "  ".into()],
    });
    let (call, _) = ask(RefineRequest {
        extra_context: extra.clone(),
        ..request("send the invoice to northwind")
    });
    for part in [
        "<clipboard>\nInvoice INV-2207 for Northwind\n</clipboard>",
        "<selected_text>\nthe old title\n</selected_text>",
        "<recent_dictations>\n- First note about Kestrel.\n</recent_dictations>",
    ] {
        assert!(call.system.contains(part), "{part}");
    }
    let (neutral, _) = ask(RefineRequest {
        extra_context: extra,
        policy: Some(TextPolicy {
            cleanup: false,
            voice_edit: false,
            neutral: true,
            skip_ai_below_words: 0,
        }),
        ..request("send the invoice to northwind")
    });
    assert!(!neutral.system.contains("<clipboard>"));
}

#[test]
fn a_long_dictation_is_typed_in_paragraphs_when_asked() {
    let sentence = |label: &str| format!("{label} {}.", vec!["word"; 29].join(" "));
    let text = [sentence("One"), sentence("Two"), sentence("Three")].join(" ");
    let styled = |paragraphs| RefineRequest {
        style: Some(StyleRules {
            style: DictationStyle::Literal,
            languages: vec!["en".into()],
            paragraphs,
        }),
        policy: Some(TextPolicy::default()),
        ..request(&text)
    };
    let RefineOutcome::Raw { text: typed, .. } = done(styled(true)) else {
        panic!("expected the words as said");
    };
    assert_eq!(typed.matches("\n\n").count(), 1);
    assert_eq!(done(styled(false)), raw(&text, RefineReason::CleanupOff));
}

#[test]
fn a_chosen_cleanup_prompt_rewrites_even_with_cleanup_off_and_falls_back_to_the_words_said() {
    let chosen = |text: &str| RefineRequest {
        policy: Some(TextPolicy {
            cleanup: false,
            voice_edit: false,
            neutral: false,
            skip_ai_below_words: 3,
        }),
        prompt: Some("Write it as an email.".into()),
        vocabulary: vec![VocabularyEntry {
            term: "Kubernetes".into(),
            sounds_like: vec![],
        }],
        fuzzy: FuzzySensitivity::Low,
        ..request(text)
    };
    let (call, pending) = ask(chosen("ask ana about kubernetis"));
    assert!(
        call.prompt
            .contains("<instruction>\nWrite it as an email.\n</instruction>")
    );
    assert_eq!(
        resolve_refinement(
            pending.clone(),
            ModelReply::Text {
                text: "Hi Ana, any news on kubernetis?".into()
            }
        ),
        RefineOutcome::Rewritten {
            text: "Hi Ana, any news on Kubernetes?".into()
        }
    );
    assert_eq!(
        resolve_refinement(pending, ModelReply::TimedOut),
        raw("ask ana about Kubernetes", RefineReason::TimedOut)
    );
    assert_eq!(
        done(chosen("sounds good")),
        raw("sounds good", RefineReason::TooShort)
    );
}

/// Cleanup turned "tu peux" into "pouvez-vous" and "você" into "o senhor", so a message to a friend
/// read as a letter. A person who asks for formal text still gets it.
#[test]
fn cleanup_keeps_how_the_speaker_addresses_the_reader_unless_the_person_asked_otherwise() {
    for text in [
        "euh tu peux m'envoyer le fichier demain matin",
        "então você consegue me mandar o arquivo amanhã",
    ] {
        let system = ask(RefineRequest {
            instructions: Some("Sempre trate o leitor por o senhor.".into()),
            ..request(text)
        })
        .0
        .system;
        let rule = system.find("Address the reader exactly").unwrap();
        assert!(system[rule..].contains(r#""tu" stays "tu" and "vous" stays "vous" in French"#));
        assert!(system[rule..].contains(r#"never become "o senhor" or "a senhora" in Portuguese"#));
        assert!(rule < system.find("Sempre trate o leitor").unwrap());
        assert!(system.contains("Follow them over everything above wherever they conflict"));
    }
    let (call, _) = ask(RefineRequest {
        prompt: Some("Write it as a formal email.".into()),
        ..request("tu peux m'envoyer le fichier demain matin")
    });
    assert!(call.system.contains(
        "Address the reader as the dictated text does (\"tu\" or \"vous\", \"você\" or \"o senhor\", \"du\" or \"Sie\"), unless the prompt asks for another tone or formality."
    ));
}
