//! Cleanup of a finished dictation and editing a selection by voice, through the one model the
//! person selected, and rewriting a dictation by a spoken instruction. The core decides whether a
//! model call happens and what it says, and what of the reply may be typed; the caller only makes
//! the call. There is never a second route: a failure types the raw words (cleanup), the words
//! before the spoken instruction (a rewrite), or nothing (an edit). The dictation's style is
//! applied last to whatever a dictation that edits nothing types.

mod accept;
mod neutral;
mod prompt;

use serde::{Deserialize, Serialize};

use crate::context::{ContextSnapshot, MAX_BEFORE_LENGTH};
use crate::fuzzy::{FuzzySensitivity, fuzzy_dictionary};
use crate::paragraphs::{paragraphs, word_count};
use crate::replace::Replacement;
use crate::spoken::{SpokenRules, apply_spoken_rules};
use crate::stop_phrase::StopPhrase;
use crate::style::{DictationStyle, StyleRules, apply_style};
use crate::terms::{MAX_TERMS, rank_sources};
use crate::text::{char_len, tail_chars};
use crate::vocabulary::{VocabularyEntry, apply_dictionary, protect_dictionary};
use crate::voice_prompt::{Instruction, VoicePrompt, assistant_instruction, instruction};

/// Cleanup is a nicety: past this, the raw transcript is typed instead of waiting.
pub const CLEANUP_DEADLINE_MS: u32 = 6_000;
/// Editing a selection is the whole point, so it waits longer and never types the raw words.
pub const EDIT_DEADLINE_MS: u32 = 17_000;
/// The bounds of the person's own cleanup deadline: shorter can't fit a model call, longer
/// keeps them waiting for words they already said.
pub const MIN_CLEANUP_DEADLINE_MS: u32 = 1_000;
pub const MAX_CLEANUP_DEADLINE_MS: u32 = 30_000;
pub const MAX_TEXT_LENGTH: usize = 20_000;
pub const MAX_SELECTION_LENGTH: usize = 20_000;
pub const MAX_INSTRUCTIONS_LENGTH: usize = 4_100;
/// The longest cleanup prompt the person can name and choose.
pub const MAX_PROMPT_LENGTH: usize = 4_100;

/// The person's explicit choices, read at the start of the operation. Both default off.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TextPolicy {
    /// Clean up plain dictation with the selected model.
    pub cleanup: bool,
    /// Treat a dictation over selected text as an instruction to edit it.
    pub voice_edit: bool,
    /// Rewrite plain dictation in plain, neutral wording, in place of cleanup. The caller sets it
    /// only when the model runs on this computer.
    #[serde(default)]
    pub neutral: bool,
    /// A dictation of fewer words than this is typed without cleanup, a neutral rewrite or the
    /// chosen cleanup prompt, at once; 0 sends every dictation to the model.
    #[serde(default)]
    pub skip_ai_below_words: u32,
}

/// What else the person chose to give cleanup, read on this computer as the dictation started.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExtraContext {
    /// The text on the clipboard.
    pub clipboard: Option<String>,
    /// The text selected in the field, which the dictation replaces.
    pub selection: Option<String>,
    /// The person's dictations of the last minutes, oldest first.
    #[serde(default)]
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RefineRequest {
    pub operation_id: String,
    pub now_ms: u64,
    /// The dictation's one final transcript.
    pub text: String,
    /// The selected text, when the dictation edits it.
    pub selection: Option<String>,
    /// `None` when the person's choices couldn't be read: nothing is sent anywhere.
    pub policy: Option<TextPolicy>,
    /// Whether the selected model connection is usable now.
    pub model_ready: bool,
    pub terms: Vec<String>,
    pub replacements: Vec<Replacement>,
    /// Dictionary terms with their misheard spellings, which become the term in what is typed
    /// and are named in the prompt.
    #[serde(default)]
    pub vocabulary: Vec<VocabularyEntry>,
    pub instructions: Option<String>,
    /// The text before the caret in a Librelog field (chat).
    pub before: Option<String>,
    /// What the native side read for this operation, after its privacy decision.
    pub context: Option<ContextSnapshot>,
    /// Spoken commands to apply to a dictation that edits nothing, before the replacements and
    /// any cleanup, so they hold even with cleanup off.
    pub spoken: Option<SpokenRules>,
    /// How long cleanup waits for the model before typing the words as said; `None` keeps
    /// [`CLEANUP_DEADLINE_MS`]. An edit waits at least [`EDIT_DEADLINE_MS`], since it has no raw
    /// words to fall back to. A rewrite by voice waits as long as cleanup.
    pub deadline_ms: Option<u32>,
    /// Rewrite by voice, while the person has it on: a dictation that edits nothing and says its
    /// phrase is rewritten as the words after the phrase ask, in place of cleanup.
    pub voice_prompt: Option<VoicePrompt>,
    /// How a dictation that edits nothing is written once its replacements, cleanup or rewrite
    /// are done; `None` leaves it as it is.
    pub style: Option<StyleRules>,
    /// The stop phrase that ended this hands-free dictation, which leaves its end before
    /// anything else reads it; `None` when the dictation ended another way.
    #[serde(default)]
    pub stop_phrase: Option<StopPhrase>,
    /// The assistant's name: a dictation that edits nothing and starts "Hey <name>, …" is an
    /// instruction for the model, as a rewrite phrase with nothing before it is. `None` while
    /// the person gave it no name.
    #[serde(default)]
    pub assistant_name: Option<String>,
    /// The clipboard, selection and recent dictations, for cleanup and rewrites only.
    #[serde(default)]
    pub extra_context: Option<ExtraContext>,
    /// How close a word must be to a Dictionary term to be written as it.
    #[serde(default)]
    pub fuzzy: FuzzySensitivity,
    /// The cleanup prompt the person chose: a dictation that edits nothing is rewritten as it
    /// says, in place of cleanup or Neutral voice, whether or not cleanup is on. A spoken
    /// rewrite still wins. `None` while they chose none.
    #[serde(default)]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RefineReason {
    CleanupOff,
    VoiceEditOff,
    NoModel,
    PolicyUnreadable,
    TooLong,
    TimedOut,
    Failed,
    EmptyReply,
    Malformed,
    /// The reply was much longer than what was said: it answered or added to it.
    Answered,
    /// The reply left out most of what was said.
    Dropped,
    /// The reply repeated the text already before the caret.
    RepeatsBefore,
    /// The reply looped over a phrase.
    Repetition,
    /// A neutral rewrite changed a number, a negation or a quoted, code or link span, or is
    /// about something else.
    Changed,
    /// The dictation was shorter than the person's limit for the model.
    TooShort,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RefineOutcome {
    /// Type `text`, the cleaned dictation with replacements applied.
    Cleaned { text: String },
    /// Type `text`, the raw transcript with replacements applied.
    Raw { text: String, reason: RefineReason },
    /// Replace the selection with `text`, which keeps the selection's edge whitespace.
    Edited { text: String },
    /// Type nothing; the selection stays as it was.
    EditFailed { reason: RefineReason },
    /// Type `text`, the dictation rewritten as its spoken instruction asked.
    Rewritten { text: String },
    /// Type `text`, what was said before the rewrite's phrase (the whole dictation when nothing
    /// was), since the rewrite could not be made.
    RewriteFailed { text: String, reason: RefineReason },
    /// The dictation was only the rewrite's phrase: there is nothing to rewrite, so type nothing.
    NothingToRewrite,
    /// The operation was cancelled; type nothing.
    Cancelled,
    /// Nothing was said.
    Empty,
}

/// The one model call to make, and the deadline after which it no longer counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelCall {
    pub system: String,
    pub prompt: String,
    pub deadline_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RefineKind {
    Cleanup,
    Edit,
    Rewrite,
    Neutral,
    /// Rewritten by the cleanup prompt the person chose.
    Prompt,
}

/// What the reply is checked against; passed back unchanged with the reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PendingRefinement {
    pub kind: RefineKind,
    pub raw: String,
    pub selection: Option<String>,
    pub before: Option<String>,
    pub instructed: bool,
    pub replacements: Vec<Replacement>,
    pub style: Option<StyleRules>,
    #[serde(default)]
    pub vocabulary: Vec<VocabularyEntry>,
    #[serde(default)]
    pub fuzzy: FuzzySensitivity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RefinePlan {
    /// No model call: the outcome is already known.
    Done { outcome: RefineOutcome },
    /// Make `call`, then resolve its reply with `pending`.
    Ask {
        call: ModelCall,
        pending: PendingRefinement,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ModelReply {
    Text {
        text: String,
    },
    /// The deadline passed first.
    TimedOut,
    /// The operation was cancelled.
    Cancelled,
    /// The model call failed; why is not carried, so no provider text is kept.
    Failed,
}

/// What a dictation that edits nothing types: `text` with the person's replacements and
/// Dictionary spellings, words close to a term written as it when they asked for that, in their
/// style, and in paragraphs when they asked for them.
fn finish(
    text: &str,
    replacements: &[Replacement],
    vocabulary: &[VocabularyEntry],
    fuzzy: FuzzySensitivity,
    style: Option<&StyleRules>,
) -> String {
    let near = fuzzy_dictionary(text, vocabulary, fuzzy);
    let written = written(&near, replacements, vocabulary, style);
    match style {
        Some(rules) if rules.paragraphs && rules.style != DictationStyle::Notes => {
            paragraphs(&written)
        }
        _ => written,
    }
}

fn written(
    text: &str,
    replacements: &[Replacement],
    vocabulary: &[VocabularyEntry],
    style: Option<&StyleRules>,
) -> String {
    let style = style.filter(|style| style.style != DictationStyle::Literal);
    let protected = style.and_then(|_| protect_dictionary(text, replacements, vocabulary));
    match (style, protected) {
        (Some(_), Some(protected)) if protected.alone => protected.restore(&protected.text),
        (Some(style), Some(protected)) => protected.restore(&apply_style(&protected.text, style)),
        (Some(style), None) => {
            apply_style(&apply_dictionary(text, replacements, vocabulary), style)
        }
        (None, _) => apply_dictionary(text, replacements, vocabulary),
    }
}

fn bounded(text: Option<&str>, limit: usize) -> Option<String> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| tail_chars(text, limit).to_owned())
}

/// Whether and how to refine this dictation. Decided from the request alone: the policy,
/// whether the selected model is usable, and the bounds. Context belonging to another
/// operation, or too old, is left out.
pub fn prepare_refinement(request: RefineRequest) -> RefinePlan {
    match plan(request) {
        RefinePlan::Done { outcome } => RefinePlan::Done {
            outcome: typed(outcome),
        },
        ask => ask,
    }
}

/// What to type once the model call settled.
pub fn resolve_refinement(pending: PendingRefinement, reply: ModelReply) -> RefineOutcome {
    typed(resolve(pending, reply))
}

/// A dictation its style left without words (it was only hesitations) types nothing.
fn typed(outcome: RefineOutcome) -> RefineOutcome {
    match &outcome {
        RefineOutcome::Cleaned { text }
        | RefineOutcome::Raw { text, .. }
        | RefineOutcome::Rewritten { text }
        | RefineOutcome::RewriteFailed { text, .. }
            if text.trim().is_empty() =>
        {
            RefineOutcome::Empty
        }
        _ => outcome,
    }
}

fn plan(request: RefineRequest) -> RefinePlan {
    let done = |outcome| RefinePlan::Done { outcome };
    let selection = request.selection.as_deref().filter(|s| !s.is_empty());
    // An instruction to edit a selection is the model's to read as said.
    let spoken = request.spoken.as_ref().filter(|_| selection.is_none());
    let said = match &request.stop_phrase {
        Some(phrase) => phrase.strip(request.text.trim()),
        None => request.text.clone(),
    };
    let ruled = match spoken {
        Some(rules) => apply_spoken_rules(said.trim(), rules),
        None => said,
    };
    let raw = ruled.trim();
    if raw.is_empty() {
        return done(RefineOutcome::Empty);
    }
    let style = request.style.as_ref().filter(|_| selection.is_none());
    let fallback = |reason| RefineOutcome::Raw {
        text: finish(
            raw,
            &request.replacements,
            &request.vocabulary,
            request.fuzzy,
            style,
        ),
        reason,
    };
    let edit_failed = |reason| RefineOutcome::EditFailed { reason };
    let rewrite = request
        .assistant_name
        .as_deref()
        .filter(|_| selection.is_none())
        .and_then(|name| assistant_instruction(raw, name))
        .or_else(|| {
            request
                .voice_prompt
                .as_ref()
                .filter(|_| selection.is_none())
                .and_then(|voice| instruction(raw, voice))
        });
    let rewrite_failed = |instruction: &Instruction, reason| RefineOutcome::RewriteFailed {
        text: finish(
            instruction.text().unwrap_or(raw),
            &request.replacements,
            &request.vocabulary,
            request.fuzzy,
            style,
        ),
        reason,
    };
    if rewrite == Some(Instruction::Nothing) {
        return done(RefineOutcome::NothingToRewrite);
    }
    let Some(policy) = request.policy else {
        return done(match (selection, &rewrite) {
            (Some(_), _) => edit_failed(RefineReason::PolicyUnreadable),
            (None, Some(instruction)) => {
                rewrite_failed(instruction, RefineReason::PolicyUnreadable)
            }
            (None, None) => fallback(RefineReason::PolicyUnreadable),
        });
    };
    let context = request
        .context
        .clone()
        .and_then(|snapshot| snapshot.usable_for(&request.operation_id, request.now_ms));
    let terms = rank_sources(
        [
            request.terms.iter().map(String::as_str).collect::<Vec<_>>(),
            context
                .iter()
                .flat_map(|c| c.terms.iter().map(String::as_str))
                .collect(),
        ],
        MAX_TERMS,
    );
    let instructions = bounded(request.instructions.as_deref(), MAX_INSTRUCTIONS_LENGTH);

    if let Some(selection) = selection {
        if !policy.voice_edit {
            return done(edit_failed(RefineReason::VoiceEditOff));
        }
        if !request.model_ready {
            return done(edit_failed(RefineReason::NoModel));
        }
        if char_len(raw) > MAX_TEXT_LENGTH || char_len(selection) > MAX_SELECTION_LENGTH {
            return done(edit_failed(RefineReason::TooLong));
        }
        let prompt = prompt::edit(
            raw,
            selection,
            &terms,
            &request.vocabulary,
            instructions.as_deref(),
        );
        return RefinePlan::Ask {
            call: ModelCall {
                system: prompt.system,
                prompt: prompt.prompt,
                deadline_ms: request.deadline_ms.map_or(EDIT_DEADLINE_MS, |chosen| {
                    chosen.clamp(EDIT_DEADLINE_MS, MAX_CLEANUP_DEADLINE_MS)
                }),
            },
            pending: PendingRefinement {
                kind: RefineKind::Edit,
                raw: raw.to_owned(),
                selection: Some(selection.to_owned()),
                before: None,
                instructed: instructions.is_some(),
                replacements: Vec::new(),
                style: None,
                vocabulary: Vec::new(),
                fuzzy: FuzzySensitivity::Off,
            },
        };
    }

    let screen = context.as_ref().and_then(|c| c.screen.as_deref());
    let extra = request.extra_context.as_ref();
    let deadline_ms = request.deadline_ms.map_or(CLEANUP_DEADLINE_MS, |chosen| {
        chosen.clamp(MIN_CLEANUP_DEADLINE_MS, MAX_CLEANUP_DEADLINE_MS)
    });
    if let Some(instruction) = &rewrite {
        if !request.model_ready {
            return done(rewrite_failed(instruction, RefineReason::NoModel));
        }
        if char_len(raw) > MAX_TEXT_LENGTH {
            return done(rewrite_failed(instruction, RefineReason::TooLong));
        }
        let prompt = prompt::rewrite(
            instruction.text(),
            instruction.prompt(),
            &terms,
            &request.vocabulary,
            screen,
            extra,
            instructions.as_deref(),
        );
        return RefinePlan::Ask {
            call: ModelCall {
                system: prompt.system,
                prompt: prompt.prompt,
                deadline_ms,
            },
            pending: PendingRefinement {
                kind: RefineKind::Rewrite,
                raw: instruction.text().unwrap_or(raw).to_owned(),
                selection: None,
                before: None,
                instructed: true,
                replacements: request.replacements,
                style: style.cloned(),
                vocabulary: request.vocabulary,
                fuzzy: request.fuzzy,
            },
        };
    }

    let named = bounded(request.prompt.as_deref(), MAX_PROMPT_LENGTH);
    if (policy.neutral || policy.cleanup || named.is_some())
        && word_count(raw) < policy.skip_ai_below_words as usize
    {
        return done(fallback(RefineReason::TooShort));
    }

    if let Some(chosen) = &named {
        if !request.model_ready {
            return done(fallback(RefineReason::NoModel));
        }
        if char_len(raw) > MAX_TEXT_LENGTH {
            return done(fallback(RefineReason::TooLong));
        }
        let prompt = prompt::named(
            raw,
            chosen,
            &terms,
            &request.vocabulary,
            screen,
            extra,
            instructions.as_deref(),
        );
        return RefinePlan::Ask {
            call: ModelCall {
                system: prompt.system,
                prompt: prompt.prompt,
                deadline_ms,
            },
            pending: PendingRefinement {
                kind: RefineKind::Prompt,
                raw: raw.to_owned(),
                selection: None,
                before: None,
                instructed: true,
                replacements: request.replacements,
                style: style.cloned(),
                vocabulary: request.vocabulary,
                fuzzy: request.fuzzy,
            },
        };
    }

    if policy.neutral {
        if !request.model_ready {
            return done(fallback(RefineReason::NoModel));
        }
        if char_len(raw) > MAX_TEXT_LENGTH {
            return done(fallback(RefineReason::TooLong));
        }
        let prompt = prompt::neutral(
            raw,
            &terms,
            &request.vocabulary,
            spoken.is_some_and(SpokenRules::writes_marks),
        );
        return RefinePlan::Ask {
            call: ModelCall {
                system: prompt.system,
                prompt: prompt.prompt,
                deadline_ms,
            },
            pending: PendingRefinement {
                kind: RefineKind::Neutral,
                raw: raw.to_owned(),
                selection: None,
                before: None,
                instructed: false,
                replacements: request.replacements,
                style: style.cloned(),
                vocabulary: request.vocabulary,
                fuzzy: request.fuzzy,
            },
        };
    }

    if !policy.cleanup {
        return done(fallback(RefineReason::CleanupOff));
    }
    if !request.model_ready {
        return done(fallback(RefineReason::NoModel));
    }
    if char_len(raw) > MAX_TEXT_LENGTH {
        return done(fallback(RefineReason::TooLong));
    }
    let before = bounded(request.before.as_deref(), MAX_BEFORE_LENGTH).or_else(|| {
        bounded(
            context.as_ref().and_then(|c| c.before.as_deref()),
            MAX_BEFORE_LENGTH,
        )
    });
    let prompt = prompt::cleanup(
        raw,
        &terms,
        &request.vocabulary,
        screen,
        extra,
        before.as_deref(),
        instructions.as_deref(),
        spoken.is_some_and(SpokenRules::writes_marks),
    );
    RefinePlan::Ask {
        call: ModelCall {
            system: prompt.system,
            prompt: prompt.prompt,
            deadline_ms,
        },
        pending: PendingRefinement {
            kind: RefineKind::Cleanup,
            raw: raw.to_owned(),
            selection: None,
            before,
            instructed: instructions.is_some(),
            replacements: request.replacements,
            style: style.cloned(),
            vocabulary: request.vocabulary,
            fuzzy: request.fuzzy,
        },
    }
}

fn resolve(pending: PendingRefinement, reply: ModelReply) -> RefineOutcome {
    let finish = |text: &str| {
        finish(
            text,
            &pending.replacements,
            &pending.vocabulary,
            pending.fuzzy,
            pending.style.as_ref(),
        )
    };
    match pending.kind {
        RefineKind::Neutral => {
            let raw = |reason| RefineOutcome::Raw {
                text: finish(&pending.raw),
                reason,
            };
            match reply {
                ModelReply::Cancelled => RefineOutcome::Cancelled,
                ModelReply::TimedOut => raw(RefineReason::TimedOut),
                ModelReply::Failed => raw(RefineReason::Failed),
                ModelReply::Text { text } => match accept::accept_neutral(&pending.raw, &text) {
                    Ok(text) => RefineOutcome::Cleaned {
                        text: finish(&text),
                    },
                    Err(reason) => raw(reason),
                },
            }
        }
        RefineKind::Cleanup => {
            let raw = |reason| RefineOutcome::Raw {
                text: finish(&pending.raw),
                reason,
            };
            match reply {
                ModelReply::Cancelled => RefineOutcome::Cancelled,
                ModelReply::TimedOut => raw(RefineReason::TimedOut),
                ModelReply::Failed => raw(RefineReason::Failed),
                ModelReply::Text { text } => match accept::accept_cleanup(
                    &pending.raw,
                    &text,
                    pending.instructed,
                    pending.before.as_deref(),
                ) {
                    Ok(cleaned) => RefineOutcome::Cleaned {
                        text: finish(&cleaned),
                    },
                    Err(reason) => raw(reason),
                },
            }
        }
        RefineKind::Prompt => {
            let raw = |reason| RefineOutcome::Raw {
                text: finish(&pending.raw),
                reason,
            };
            match reply {
                ModelReply::Cancelled => RefineOutcome::Cancelled,
                ModelReply::TimedOut => raw(RefineReason::TimedOut),
                ModelReply::Failed => raw(RefineReason::Failed),
                ModelReply::Text { text } => match accept::accept_rewrite(&text) {
                    Ok(text) => RefineOutcome::Rewritten {
                        text: finish(&text),
                    },
                    Err(reason) => raw(reason),
                },
            }
        }
        RefineKind::Rewrite => {
            let failed = |reason| RefineOutcome::RewriteFailed {
                text: finish(&pending.raw),
                reason,
            };
            match reply {
                ModelReply::Cancelled => RefineOutcome::Cancelled,
                ModelReply::TimedOut => failed(RefineReason::TimedOut),
                ModelReply::Failed => failed(RefineReason::Failed),
                ModelReply::Text { text } => match accept::accept_rewrite(&text) {
                    Ok(text) => RefineOutcome::Rewritten {
                        text: finish(&text),
                    },
                    Err(reason) => failed(reason),
                },
            }
        }
        RefineKind::Edit => {
            let failed = |reason| RefineOutcome::EditFailed { reason };
            let Some(selection) = pending.selection.as_deref() else {
                return failed(RefineReason::Malformed);
            };
            match reply {
                ModelReply::Cancelled => RefineOutcome::Cancelled,
                ModelReply::TimedOut => failed(RefineReason::TimedOut),
                ModelReply::Failed => failed(RefineReason::Failed),
                ModelReply::Text { text } => match accept::accept_edit(selection, &text) {
                    Ok(text) => RefineOutcome::Edited { text },
                    Err(reason) => failed(reason),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests;
