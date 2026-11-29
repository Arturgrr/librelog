import type { VocabularyEntry } from "@anlg/plugin-dictation";

import { cleanSoundsLike, normalizeKeywordList } from "~/stt/keywords";

export function formatPreferredNamesGuidance(
  entries: VocabularyEntry[],
): string {
  const spellings = new Map(
    entries.map((entry) => [
      entry.term.trim().toLocaleLowerCase(),
      entry.soundsLike ?? [],
    ]),
  );
  const normalized = normalizeKeywordList(entries.map((entry) => entry.term));
  if (normalized.length === 0) {
    return "";
  }

  const line = (term: string) => {
    const misheard = cleanSoundsLike(
      term,
      spellings.get(term.toLocaleLowerCase()) ?? [],
    );
    return misheard.length > 0
      ? `- ${term} (may be transcribed as ${misheard.join(", ")})`
      : `- ${term}`;
  };

  return `# Preferred Names

Use these names and terms exactly when they appear, even if the transcript or notes spell them differently:
${normalized.map(line).join("\n")}`;
}

export function appendPreferredNamesGuidance(
  prompt: string,
  entries: VocabularyEntry[],
): string {
  const guidance = formatPreferredNamesGuidance(entries);
  return guidance ? `${prompt}\n\n${guidance}` : prompt;
}
