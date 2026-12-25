import { parseDictionaryStrength } from "./keywords";

// The most terms one dictation sends speech-to-text (dictation-core `terms.rs`
// MAX_TERMS); the phrases replacements listen for come first.
const MAX_HEARD_TERMS = 100;

// How many tokens of terms each prompt model reads (transcribe-gguf
// `vocabulary.rs` prompt_budget).
const PROMPT_TOKENS = { whisper: 192, qwen3: 256 };

// Providers whose adapters send the keywords on, and the most each takes
// (owhisper-client); a provider missing here sends none.
const KEYWORD_LIMITS: Record<string, number> = {
  aquavoice: MAX_HEARD_TERMS,
  assemblyai: MAX_HEARD_TERMS,
  corti: MAX_HEARD_TERMS,
  fishaudio: MAX_HEARD_TERMS,
  gladia: MAX_HEARD_TERMS,
  google_cloud: MAX_HEARD_TERMS,
  google_generative_ai: MAX_HEARD_TERMS,
  gradium: MAX_HEARD_TERMS,
  meta: MAX_HEARD_TERMS,
  nari: MAX_HEARD_TERMS,
  nvidia: MAX_HEARD_TERMS,
  revai: MAX_HEARD_TERMS,
  smallestai: 100,
  speechify: MAX_HEARD_TERMS,
  soniox: MAX_HEARD_TERMS,
  speechmatics: MAX_HEARD_TERMS,
  wisprflow: MAX_HEARD_TERMS,
  xai: MAX_HEARD_TERMS,
  zoom_scribe: MAX_HEARD_TERMS,
};

/** How a speech model reads the Dictionary, or null when that isn't known. */
export type VocabularyUse =
  | { type: "none" }
  | { type: "keywords"; limit: number }
  | { type: "prompt"; tokens: number };

export function vocabularyUse(
  provider: string | undefined,
  model: string | undefined,
): VocabularyUse | null {
  if (!provider || !model) return null;
  switch (provider) {
    case "custom":
    case "local_file":
      return null;
    case "gguf":
      if (model.includes("whisper"))
        return { type: "prompt", tokens: PROMPT_TOKENS.whisper };
      if (model.includes("qwen3-asr"))
        return { type: "prompt", tokens: PROMPT_TOKENS.qwen3 };
      return { type: "none" };
    case "deepgram":
      // https://developers.deepgram.com/docs/keywords#keyword-limits
      return { type: "keywords", limit: model.includes("nova-2") ? 99 : 50 };
    case "openai":
      return model === "gpt-transcribe" || model === "gpt-live-transcribe"
        ? { type: "keywords", limit: MAX_HEARD_TERMS }
        : { type: "none" };
    case "openrouter":
      return model === "openai/gpt-transcribe"
        ? { type: "keywords", limit: MAX_HEARD_TERMS }
        : { type: "none" };
    default: {
      const limit = KEYWORD_LIMITS[provider];
      return limit ? { type: "keywords", limit } : { type: "none" };
    }
  }
}

/**
 * How many of `terms` a model that reads the Dictionary as `use` hears in one
 * dictation, at `strength`, after the phrases `replacements` listen for. A
 * prompt's tokens are estimated, since only the loaded model can count them.
 */
export function dictionaryTermsRead({
  use,
  terms,
  replacements,
  strength,
}: {
  use: VocabularyUse;
  terms: string[];
  replacements: string[];
  strength: unknown;
}): number {
  const level = parseDictionaryStrength(strength);
  if (use.type === "none" || level === "off") return 0;
  const spoken = new Set(replacements.map((from) => from.toLocaleLowerCase()));
  const heard = Math.max(0, MAX_HEARD_TERMS - spoken.size);
  if (use.type === "keywords") {
    return Math.min(terms.length, Math.max(0, use.limit - spoken.size), heard);
  }
  const budget = level === "light" ? Math.floor(use.tokens / 2) : use.tokens;
  let prompt = "";
  let read = 0;
  const fits = (term: string) => {
    if (/[,;\n<>[\]]/.test(term)) return false;
    const candidate = prompt ? `${prompt}, ${term}` : term;
    if (estimateTokens(candidate) > budget) return false;
    prompt = candidate;
    return true;
  };
  for (const from of spoken) fits(from);
  for (const term of terms.slice(0, heard)) {
    if (fits(term)) read += 1;
  }
  return read;
}

// Subword tokenizers spend about one token per three Latin letters and at
// least one per character of other scripts.
function estimateTokens(text: string) {
  let ascii = 0;
  let other = 0;
  for (const character of text) {
    if (character.charCodeAt(0) < 128) ascii += 1;
    else other += 1;
  }
  return Math.ceil(ascii / 3) + other;
}
