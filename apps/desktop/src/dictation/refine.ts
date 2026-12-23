import { t } from "@lingui/core/macro";
import type { LanguageModel } from "ai";

import type {
  DictationField,
  DictationStyle,
  ExtraContext,
  FuzzySensitivity,
  RefineOutcome,
  RefineReason,
  RefineRequest,
  Replacement,
  SpokenRules,
  SpokenSymbol,
  StopPhrase,
  SymbolTrigger,
  VocabularyEntry,
} from "@anlg/plugin-dictation";

import { NothingHeard } from "./controller";
import { fillReplacementVariables } from "./replacement-variables";

import { refineDictation } from "~/ai/dictation-refine";
import { useDictationCleanupRunsLocally } from "~/ai/hooks/useLLMConnection";
import { useConfigValue } from "~/shared/config";
import { detectsSpokenLanguage } from "~/stt/capabilities";
import { useSttFeatureSelection } from "~/stt/features";

/** The selected text could not be edited by voice; nothing was typed. */
export class VoiceEditFailed extends Error {}

/** Only the rewrite phrase was said, so there was nothing to rewrite. */
export class NothingToRewrite extends Error {}

/** Within what dictation-core keeps of the person's instructions. */
export const MAX_CLEANUP_INSTRUCTIONS = 4_000;

/** The deadlines offered for cleanup, in seconds; 6 is the one it always had. */
export const CLEANUP_DEADLINES = [3, 6, 10, 20] as const;

/** Literal first: it writes a dictation as dictation always did. */
export const DICTATION_STYLES = [
  "literal",
  "polished",
  "casual",
  "notes",
] as const satisfies readonly DictationStyle[];

/**
 * The spoken commands the person turned on, with the languages they dictate
 * in, which choose the words: only English and Portuguese have them. A
 * dictation preset's language replaces them, as it does for transcription.
 */
export function useSpokenRules(presetLanguage?: string): SpokenRules {
  const main = useConfigValue("ai_language");
  const spoken = useConfigValue("spoken_languages");
  const detected = useSpokenLanguageDetected();
  return {
    // "auto" first: the person's languages still choose the spoken commands
    // and rewrite phrases, but the style can't assume which one was spoken.
    languages: presetLanguage
      ? [presetLanguage]
      : [detected && "auto", main, ...(spoken || [])].filter(
          (language): language is string => !!language,
        ),
    fillers: useConfigValue("dictation_remove_fillers"),
    fillerWords: useConfigValue("dictation_filler_words"),
    formatting: useConfigValue("dictation_spoken_formatting"),
    symbols: useConfigValue("dictation_spoken_symbols"),
    emoji: useConfigValue("dictation_spoken_emoji"),
    acronyms: useConfigValue("dictation_spoken_acronyms"),
    disfluencies: useConfigValue("dictation_spoken_disfluencies"),
    symbolTrigger: useSymbolTrigger(),
  };
}

function useSymbolTrigger(): SymbolTrigger | null {
  const on = useConfigValue("dictation_symbol_trigger");
  const word = useConfigValue("dictation_symbol_trigger_word");
  const custom = useConfigValue("dictation_custom_symbols");
  if (!on) return null;
  return { word: word.trim() || null, symbols: parseSpokenSymbols(custom) };
}

/**
 * The person's own symbols, one "what you say = what is typed" per line;
 * lines without both sides are skipped.
 */
export function parseSpokenSymbols(lines: string[]): SpokenSymbol[] {
  return lines.flatMap((line) => {
    const split = line.indexOf("=");
    if (split < 0) return [];
    const say = line.slice(0, split).trim();
    const write = line.slice(split + 1).trim();
    return say && write ? [{ say, write }] : [];
  });
}

/** How close a word must be to a Dictionary term to be written as it. */
export const FUZZY_SENSITIVITIES = [
  "off",
  "low",
  "medium",
  "high",
] as const satisfies readonly FuzzySensitivity[];

/** One of {@link FUZZY_SENSITIVITIES}: anything else stored reads as off. */
export function fuzzySensitivity(stored: unknown): FuzzySensitivity {
  return FUZZY_SENSITIVITIES.find((level) => level === stored) ?? "off";
}

/** The numbers of words offered for skipping AI cleanup; 0 never skips. */
export const CLEANUP_SKIP_WORDS = [0, 3, 5, 8] as const;

/** One of {@link CLEANUP_SKIP_WORDS}: anything else stored reads as never. */
export function cleanupSkipWords(stored: unknown) {
  return CLEANUP_SKIP_WORDS.find((words) => words === stored) ?? 0;
}

/**
 * Whether dictation leaves the spoken language to the selected speech model:
 * the person chose to, and the model detects it.
 */
export function useSpokenLanguageDetected() {
  const auto = useConfigValue("spoken_language_auto") === true;
  const { provider, model } = useSttFeatureSelection("dictation");
  return auto && detectsSpokenLanguage(provider, model);
}

/**
 * The person's own instructions, how long cleanup and rewrites wait for the
 * model, Rewrite by voice with its phrase, the dictation style, and Neutral
 * voice, which only a model on this computer runs.
 */
export function useCleanupPreferences(): {
  instructions: string;
  deadlineMs: number;
  voicePrompt: boolean;
  voicePromptPhrase: string;
  style: DictationStyle;
  neutralVoice: boolean;
  assistantName: string;
  paragraphs: boolean;
  skipAiBelowWords: number;
  moreContext: MoreContext;
} {
  const instructions = useConfigValue("dictation_cleanup_instructions");
  const seconds = useConfigValue("dictation_cleanup_deadline_seconds");
  const voicePrompt = useConfigValue("dictation_voice_prompt");
  const voicePromptPhrase = useConfigValue("dictation_voice_prompt_phrase");
  const style = useConfigValue("dictation_style");
  const neutralVoice = useConfigValue("dictation_neutral_voice");
  const assistantName = useConfigValue("dictation_assistant_name");
  const local = useDictationCleanupRunsLocally();
  const paragraphs = useConfigValue("dictation_paragraphs");
  const skipWords = useConfigValue("dictation_cleanup_skip_words");
  const clipboard = useConfigValue("dictation_context_clipboard");
  const selection = useConfigValue("dictation_context_selection");
  const recent = useConfigValue("dictation_context_recent");
  const privacy = useConfigValue("privacy_mode");
  return {
    instructions: instructions || "",
    deadlineMs: cleanupDeadlineSeconds(seconds) * 1_000,
    voicePrompt,
    voicePromptPhrase: voicePromptPhrase || "",
    style: dictationStyle(style),
    neutralVoice: neutralVoice === true && local,
    assistantName: assistantName || "",
    paragraphs: paragraphs === true,
    skipAiBelowWords: cleanupSkipWords(skipWords),
    moreContext: {
      clipboard: clipboard === true && !privacy,
      selection: selection === true && !privacy,
      recent: recent === true && !privacy,
    },
  };
}

/** What else cleanup may read as a dictation starts, each the person's choice. */
export type MoreContext = {
  clipboard: boolean;
  selection: boolean;
  recent: boolean;
};

/** One of {@link DICTATION_STYLES}: anything else stored reads as Literal. */
export function dictationStyle(stored: unknown): DictationStyle {
  return DICTATION_STYLES.find((style) => style === stored) ?? "literal";
}

/**
 * Why a phrase can't start a rewrite by voice, or null when it can: at least
 * two words and six letters, as dictation-core requires before it uses one.
 * Empty keeps the phrases of the languages you dictate in.
 */
export function voicePromptPhraseProblem(phrase: string): string | null {
  const words = phrase
    .toLowerCase()
    .split(/[^\p{L}\p{N}'’-]+/u)
    .map((word) => word.replace(/['’-]/gu, ""))
    .filter(Boolean);
  if (!phrase.trim()) return null;
  if (words.length < 2) return t`Use at least two words.`;
  if ((words.join("").match(/\p{L}/gu)?.length ?? 0) < 6) {
    return t`Use at least six letters.`;
  }
  return null;
}

/**
 * Why a name can't call the assistant, or null when it can: at least two
 * letters, in at most three words. Empty turns it off.
 */
export function assistantNameProblem(name: string): string | null {
  if (!name.trim()) return null;
  if ((name.match(/\p{L}/gu)?.length ?? 0) < 2) {
    return t`Use at least two letters.`;
  }
  if (name.trim().split(/\s+/u).length > 3) return t`Use at most three words.`;
  return null;
}

/** Why a rewrite by voice typed the words before its phrase instead. */
export function rewriteFailedNotice(reason: RefineReason) {
  switch (reason) {
    case "noModel":
      return t`No AI model is available to rewrite this dictation, so the words before your rewrite phrase were typed.`;
    case "timedOut":
      return t`Your AI model didn't rewrite this dictation in time, so the words before your rewrite phrase were typed.`;
    default:
      return t`Your AI model couldn't rewrite this dictation, so the words before your rewrite phrase were typed.`;
  }
}

/** One of {@link CLEANUP_DEADLINES}: anything else stored reads as the default. */
export function cleanupDeadlineSeconds(stored: unknown) {
  return CLEANUP_DEADLINES.find((seconds) => seconds === stored) ?? 6;
}

/** The person's dictation choices, read when a dictation starts. */
export type RefineOptions = {
  cleanup: boolean;
  voiceEdit: boolean;
  context: boolean;
  replacements: Replacement[];
  /** Dictionary terms with the spellings they are misheard as. */
  vocabulary: VocabularyEntry[];
  spoken: SpokenRules;
  /** Empty for none: only the built-in rules apply. */
  instructions: string;
  deadlineMs: number;
  voicePrompt: boolean;
  /** Empty for the phrases of the dictated languages. */
  voicePromptPhrase: string;
  style: DictationStyle;
  /** Rewrite in neutral wording in place of cleanup; set only for a local model. */
  neutralVoice: boolean;
  /** "Hey <name>, …" is an instruction for the model; empty for none. */
  assistantName: string;
  /** Break a long dictation into paragraphs. */
  paragraphs?: boolean;
  /** Fewer words than this skip cleanup and Neutral voice; 0 or unset never. */
  skipAiBelowWords?: number;
  moreContext?: MoreContext;
  /** The chosen cleanup prompt's text, which rewrites in place of cleanup. */
  prompt?: string | null;
  /** How close a word must be to a Dictionary term to be written as it. */
  fuzzy?: FuzzySensitivity;
};

/**
 * The models dictation uses: `cleanup` for plain dictation, which may be one
 * chosen just for it, and `edit`, the selected AI model, for voice edits.
 */
export type DictationModels = {
  cleanup: LanguageModel | null;
  edit: LanguageModel | null;
};

type RefineArgs = {
  operationId: string;
  text: string;
  terms: string[];
  options: RefineOptions;
  field: DictationField | null;
  models: DictationModels;
  signal: AbortSignal;
  /** The stop phrase that ended this dictation, which leaves its end. */
  stopPhrase?: StopPhrase | null;
  /** The text before the caret in a Librelog field (chat), to read on from. */
  before?: string | null;
  /** The clipboard, selection and recent dictations read for this dictation. */
  extraContext?: ExtraContext | null;
};

/**
 * How dictation-core and the model refine a transcript: spoken commands, the
 * person's replacements, and cleanup or a voice edit with their instructions,
 * model and deadline. Dictation and Settings' "Try it" both run this.
 */
export function refineOutcome({
  operationId,
  text,
  terms,
  options,
  field,
  models,
  signal,
  stopPhrase = null,
  before = null,
  extraContext = null,
  onModelError,
}: RefineArgs & {
  onModelError?: (error: unknown) => void;
}): Promise<RefineOutcome> {
  // Only a selection whose field can be checked again before the edit is
  // written, and only with a model to edit it: without one, the words are
  // typed over the selection as said.
  const selection =
    options.voiceEdit && models.edit && field?.fingerprint
      ? field.selection
      : null;
  const model = selection ? models.edit : models.cleanup;
  return refineDictation({
    model,
    instructionModel: models.edit,
    signal,
    onModelError,
    request: {
      operationId,
      nowMs: Date.now(),
      text,
      selection,
      policy: {
        cleanup: options.cleanup,
        voiceEdit: options.voiceEdit,
        neutral: options.neutralVoice,
        skipAiBelowWords: options.skipAiBelowWords ?? 0,
      },
      modelReady: model !== null,
      terms,
      replacements: fillReplacementVariables(options.replacements, new Date()),
      vocabulary: options.vocabulary,
      instructions: options.instructions.trim() || null,
      before,
      context: options.context ? (field?.context ?? null) : null,
      spoken: options.spoken,
      deadlineMs: options.deadlineMs,
      voicePrompt: options.voicePrompt
        ? {
            phrase: options.voicePromptPhrase.trim() || null,
            languages: options.spoken.languages,
          }
        : null,
      style: {
        style: options.style,
        languages: options.spoken.languages,
        paragraphs: options.paragraphs ?? false,
      },
      stopPhrase,
      assistantName: options.assistantName.trim() || null,
      extraContext,
      fuzzy: options.fuzzy ?? "off",
      prompt: options.prompt?.trim() || null,
    },
  });
}

/**
 * The request that cleans up text already typed, `selection`, as a dictation
 * would be: the person's cleanup model, instructions, deadline, Dictionary and
 * style, asked for by the shortcut whether or not dictations are cleaned up.
 * Typed words are not spoken, so spoken commands and the rewrite phrase never
 * apply.
 */
export function typedTextRequest({
  operationId,
  selection,
  terms,
  options,
  field,
  modelReady,
}: {
  operationId: string;
  selection: string;
  terms: string[];
  options: RefineOptions;
  field: DictationField | null;
  modelReady: boolean;
}): RefineRequest {
  return {
    operationId,
    nowMs: Date.now(),
    text: selection.trim(),
    selection: null,
    policy: { cleanup: true, voiceEdit: false },
    modelReady,
    terms,
    replacements: fillReplacementVariables(options.replacements, new Date()),
    vocabulary: options.vocabulary,
    instructions: options.instructions.trim() || null,
    before: null,
    context: options.context ? (field?.context ?? null) : null,
    spoken: null,
    deadlineMs: options.deadlineMs,
    voicePrompt: null,
    style: { style: options.style, languages: options.spoken.languages },
    stopPhrase: null,
    fuzzy: options.fuzzy ?? "off",
  };
}

/**
 * What replaces `selection` once its cleanup settled, keeping the selection's
 * own leading and trailing whitespace; null when nothing would change.
 */
export function typedTextReplacement(
  selection: string,
  outcome: RefineOutcome,
): string | null {
  if (outcome.type !== "cleaned" && outcome.type !== "raw") return null;
  const text = outcome.text.trim();
  if (!text) return null;
  const lead = /^\s*/u.exec(selection)?.[0] ?? "";
  const trail = /\s*$/u.exec(selection)?.[0] ?? "";
  const replaced = `${lead}${text}${trail}`;
  return replaced === selection ? null : replaced;
}

/**
 * What to type for a transcript: the words with the spoken commands the person
 * turned on and their replacements, cleaned up or rewritten by their model when
 * they asked for it, in their style, or a voice edit of the selected text.
 * `notice` says why a spoken rewrite typed the words before its phrase instead.
 * Throws when nothing should be typed.
 */
export async function refineTranscript(
  args: RefineArgs,
): Promise<{ text: string; edit: boolean; notice?: string }> {
  const outcome = await refineOutcome(args);
  switch (outcome.type) {
    case "cleaned":
    case "raw":
    case "rewritten":
      return { text: outcome.text, edit: false };
    case "rewriteFailed":
      return {
        text: outcome.text,
        edit: false,
        notice: rewriteFailedNotice(outcome.reason),
      };
    case "nothingToRewrite":
      throw new NothingToRewrite(
        t`You only said your rewrite phrase, so there was nothing to rewrite and nothing was typed.`,
      );
    case "edited":
      return { text: outcome.text, edit: true };
    case "editFailed":
      throw new VoiceEditFailed(
        t`Could not edit the selected text with your AI model. It was left unchanged.`,
      );
    case "empty":
      throw new NothingHeard();
    case "cancelled":
      args.signal.throwIfAborted();
      throw new Error(t`Dictation cancelled.`);
  }
}
