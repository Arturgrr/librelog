import type { VocabularyEntry } from "@anlg/plugin-dictation";
import type { KeywordBoost } from "@anlg/plugin-transcription";

export function normalizeKeywordList(words: string[]): string[] {
  const seen = new Set<string>();
  const result: string[] = [];

  for (const word of words) {
    const normalized = word.trim().replace(/\s+/g, " ");
    const key = normalized.toLocaleLowerCase();
    if (normalized.length < 2 || seen.has(key)) {
      continue;
    }
    seen.add(key);
    result.push(normalized);
  }

  return result;
}

export function parseDictionaryTermsText(value: string): string[] {
  return normalizeKeywordList(
    value
      .split(/[\n,]/)
      .map((term) => term.trim())
      .filter(Boolean),
  );
}

export function formatDictionaryTerms(terms: string[]): string {
  return normalizeKeywordList(terms).join("\n");
}

export function parseDictionaryTermsJson(value: unknown): string[] {
  return parseDictionaryEntries(value, null).map((entry) => entry.term);
}

// The bounds dictation applies misheard spellings within (dictation-core `vocabulary.rs`).
export const MAX_DICTIONARY_TERM_LENGTH = 64;
export const MAX_DICTIONARY_TERMS = 500;
export const MAX_SOUNDS_LIKE = 16;

/**
 * The Dictionary as entries: `terms`, the stored list of terms, with the
 * misheard spellings `soundsLike` stores for them. Terms stay a list of
 * strings, which every build reads; an entry object in it is read too.
 */
export function parseDictionaryEntries(
  terms: unknown,
  soundsLike: unknown,
): VocabularyEntry[] {
  const spellings = new Map<string, string[]>();
  const names: string[] = [];
  const addSpellings = (entry: unknown) => {
    if (!isEntry(entry)) return;
    const key = normalizeKeywordList([entry.term])[0]?.toLocaleLowerCase();
    if (!key || !Array.isArray(entry.soundsLike)) return;
    spellings.set(
      key,
      cleanSoundsLike(entry.term, [
        ...(spellings.get(key) ?? []),
        ...entry.soundsLike.filter(
          (spelling): spelling is string => typeof spelling === "string",
        ),
      ]),
    );
  };

  for (const entry of jsonArray(terms)) {
    if (typeof entry === "string") names.push(entry);
    else if (isEntry(entry)) {
      names.push(entry.term);
      addSpellings(entry);
    }
  }
  for (const entry of jsonArray(soundsLike)) addSpellings(entry);

  return normalizeKeywordList(names).map((term) => ({
    term,
    soundsLike: spellings.get(term.toLocaleLowerCase()) ?? [],
  }));
}

/** The settings that store `entries`; terms without spellings stay out of the second. */
export function dictionaryEntriesSettings(entries: VocabularyEntry[]) {
  return {
    personalization_dictionary_terms: JSON.stringify(
      entries.map((entry) => entry.term),
    ),
    personalization_dictionary_sounds_like: JSON.stringify(
      entries
        .filter((entry) => entry.soundsLike?.length)
        .map(({ term, soundsLike }) => ({ term, soundsLike })),
    ),
  };
}

/** Comma-separated misheard spellings, as typed in Settings. */
export function parseSoundsLikeText(value: string): string[] {
  return value
    .split(",")
    .map((spelling) => spelling.trim().replace(/\s+/g, " "))
    .filter(Boolean);
}

/** Each spelling once, never the term itself, within the bounds. */
export function cleanSoundsLike(term: string, spellings: string[]): string[] {
  const seen = new Set([term.trim().toLocaleLowerCase()]);
  const result: string[] = [];
  for (const spelling of spellings) {
    const cleaned = spelling.trim().replace(/\s+/g, " ");
    const key = cleaned.toLocaleLowerCase();
    if (
      !cleaned ||
      seen.has(key) ||
      [...cleaned].length > MAX_DICTIONARY_TERM_LENGTH
    ) {
      continue;
    }
    seen.add(key);
    result.push(cleaned);
  }
  return result.slice(0, MAX_SOUNDS_LIKE);
}

/** What note search also looks for when a query says a Dictionary term. */
export function dictionarySearchAliases(entries: VocabularyEntry[]) {
  return entries
    .filter((entry) => entry.soundsLike?.length)
    .map((entry) => ({
      term: entry.term,
      alternatives: entry.soundsLike ?? [],
    }));
}

function isEntry(
  value: unknown,
): value is { term: string; soundsLike?: unknown } {
  return (
    !!value &&
    typeof value === "object" &&
    typeof (value as { term?: unknown }).term === "string"
  );
}

function jsonArray(value: unknown): unknown[] {
  if (Array.isArray(value)) return value;
  if (typeof value !== "string") return [];
  try {
    const parsed = JSON.parse(value);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export const DICTIONARY_STRENGTHS = [
  "off",
  "light",
  "normal",
  "strong",
] as const;
export type DictionaryStrength = (typeof DICTIONARY_STRENGTHS)[number];

export function parseDictionaryStrength(value: unknown): DictionaryStrength {
  return (
    DICTIONARY_STRENGTHS.find((strength) => strength === value) ?? "normal"
  );
}

const NO_TERMS: string[] = [];

/** The Dictionary terms speech-to-text hears: none while their strength is off. */
export function heardDictionaryTerms(terms: string[], strength: unknown) {
  return parseDictionaryStrength(strength) === "off" ? NO_TERMS : terms;
}

/** The weight providers that take one give the keywords. */
export function dictionaryKeywordBoost(strength: unknown): KeywordBoost {
  const parsed = parseDictionaryStrength(strength);
  return parsed === "off" ? "normal" : parsed;
}
