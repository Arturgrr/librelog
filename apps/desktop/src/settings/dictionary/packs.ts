import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

import type { VocabularyEntry } from "@anlg/plugin-dictation";

import {
  dictionaryEntriesSettings,
  normalizeKeywordList,
  parseDictionaryEntries,
} from "~/stt/keywords";

/**
 * A Dictionary term as Settings lists it: turned off, it stays in the list
 * but dictation, meetings and search leave it out.
 */
export type DictionaryItem = VocabularyEntry & { disabled?: boolean };

/**
 * The Dictionary with its turned-off terms, in the order they were added.
 * Turned-off terms live in their own setting, so every reader of the terms
 * (dictation, meetings, the CLI, older builds) skips them without knowing
 * about it; a term that is also on wins over its turned-off copy.
 */
export function mergeDictionaryItems(
  active: VocabularyEntry[],
  disabledRaw: unknown,
): DictionaryItem[] {
  const on = new Set(active.map((entry) => entry.term.toLocaleLowerCase()));
  const off = parseDictionaryEntries(disabledRaw, null)
    .filter((entry) => !on.has(entry.term.toLocaleLowerCase()))
    .map((entry) => ({ ...entry, disabled: true }));
  return [...active, ...off];
}

/** The settings that store `items`: the terms that are on, and those turned off. */
export function dictionaryItemsSettings(items: DictionaryItem[]) {
  const strip = ({ term, soundsLike }: DictionaryItem): VocabularyEntry => ({
    term,
    soundsLike: soundsLike ?? [],
  });
  return {
    ...dictionaryEntriesSettings(
      items.filter((item) => !item.disabled).map(strip),
    ),
    personalization_dictionary_disabled: JSON.stringify(
      items.filter((item) => item.disabled).map(strip),
    ),
  };
}

/** `items` with `term` turned on or off. */
export function toggleDictionaryItem(
  items: DictionaryItem[],
  term: string,
  disabled: boolean,
): DictionaryItem[] {
  return items.map((item) =>
    item.term === term ? { ...item, disabled: disabled || undefined } : item,
  );
}

/**
 * How many of `texts` (dictations as typed) use each term, by its lower-case
 * key: a term counts once per text it appears in as a whole word or phrase,
 * written as itself or as one of its misheard spellings, which dictation
 * writes as the term.
 */
export function countTermUsage(
  items: VocabularyEntry[],
  texts: string[],
): Map<string, number> {
  const counts = new Map<string, number>();
  const patterns = items.map((item) => ({
    key: item.term.toLocaleLowerCase(),
    pattern: new RegExp(
      `(?<![\\p{L}\\p{N}])(?:${[item.term, ...(item.soundsLike ?? [])]
        .map(escapeRegExp)
        .join("|")})(?![\\p{L}\\p{N}])`,
      "iu",
    ),
  }));
  for (const text of texts) {
    for (const { key, pattern } of patterns) {
      if (pattern.test(text)) counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  }
  return counts;
}

function escapeRegExp(value: string) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** A ready-made set of terms on one subject, added to the Dictionary in one go. */
export type DictionaryPack = {
  id: string;
  name: MessageDescriptor;
  terms: string[];
};

export const DICTIONARY_PACKS: DictionaryPack[] = [
  {
    id: "software",
    name: msg`Software development`,
    terms: [
      "GitHub",
      "GitLab",
      "TypeScript",
      "JavaScript",
      "Python",
      "Rust",
      "Kubernetes",
      "Docker",
      "PostgreSQL",
      "SQLite",
      "Redis",
      "GraphQL",
      "REST API",
      "JSON",
      "YAML",
      "OAuth",
      "WebSocket",
      "localhost",
      "npm",
      "pnpm",
      "React",
      "Next.js",
      "Tailwind",
      "Vite",
      "pull request",
      "CI/CD",
    ],
  },
  {
    id: "ai",
    name: msg`AI and machine learning`,
    terms: [
      "OpenAI",
      "ChatGPT",
      "Anthropic",
      "Claude",
      "Gemini",
      "Llama",
      "Mistral",
      "Ollama",
      "LM Studio",
      "Hugging Face",
      "PyTorch",
      "LLM",
      "RAG",
      "embeddings",
      "fine-tuning",
      "Whisper",
      "Parakeet",
      "MCP",
    ],
  },
  {
    id: "business",
    name: msg`Business and meetings`,
    terms: [
      "OKR",
      "KPI",
      "ROI",
      "SaaS",
      "B2B",
      "B2C",
      "MRR",
      "ARR",
      "churn",
      "roadmap",
      "stakeholder",
      "kickoff",
      "follow-up",
      "onboarding",
      "go-to-market",
      "EBITDA",
    ],
  },
  {
    id: "design",
    name: msg`Product and design`,
    terms: [
      "Figma",
      "FigJam",
      "Storybook",
      "UX",
      "UI",
      "wireframe",
      "mockup",
      "design system",
      "user story",
      "Jira",
      "Linear",
      "Notion",
      "MVP",
      "A/B test",
    ],
  },
];

/** How many of `pack`'s terms the Dictionary has, on or off. */
export function packCoverage(pack: DictionaryPack, items: DictionaryItem[]) {
  const have = new Set(items.map((item) => item.term.toLocaleLowerCase()));
  return pack.terms.filter((term) => have.has(term.toLocaleLowerCase())).length;
}

/**
 * `items` with `pack`'s missing terms added, on, within `max` terms in all;
 * a term already there, even turned off, is left as it is.
 */
export function addPack(
  items: DictionaryItem[],
  pack: DictionaryPack,
  max: number,
): DictionaryItem[] {
  const have = new Set(items.map((item) => item.term.toLocaleLowerCase()));
  const added = normalizeKeywordList(pack.terms)
    .filter((term) => !have.has(term.toLocaleLowerCase()))
    .slice(0, Math.max(0, max - items.length))
    .map((term) => ({ term, soundsLike: [] }));
  return [...items, ...added];
}

/**
 * `items` without `pack`'s terms that are still as the pack added them: a
 * term given misheard spellings since is the person's own now, and stays.
 */
export function removePack(
  items: DictionaryItem[],
  pack: DictionaryPack,
): DictionaryItem[] {
  const terms = new Set(pack.terms.map((term) => term.toLocaleLowerCase()));
  return items.filter(
    (item) =>
      !terms.has(item.term.toLocaleLowerCase()) ||
      (item.soundsLike?.length ?? 0) > 0,
  );
}
