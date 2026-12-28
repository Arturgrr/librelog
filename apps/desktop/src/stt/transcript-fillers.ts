/**
 * Hesitations a speech model writes down verbatim ("um", "uhh", "hã"), hidden
 * from a meeting transcript when the person chooses. The same sounds, by
 * language, that the dictation leaves out (crates/dictation-core's
 * spoken/fillers.rs), and only sounds that are never words, so "é" the verb,
 * "tipo", "então" or "like" always stay.
 */

import { getBaseLanguageCode } from "~/settings/general/language";

type LanguageFillers = {
  /** Exactly these words. */
  words?: string[];
  /** These words, their last letter held as long as the speaker held it. */
  held: string[];
  /**
   * Ordinary words that sound like another language's hesitation: "um" is
   * Portuguese for "a", "er" is German for "he". They stay whenever this is
   * one of the person's languages.
   */
  ordinary: string[];
};

const LANGUAGES: Record<string, LanguageFillers> = {
  en: { words: ["erm", "er"], held: ["um", "uh", "ah"], ordinary: ["hum"] },
  pt: {
    words: ["ãh", "ahn", "ãhn"],
    held: ["éé", "hã", "hum", "hm"],
    ordinary: ["um", "ah", "em"],
  },
  es: { held: ["eh", "ehm", "em", "mm", "hm"], ordinary: ["ah"] },
  fr: { held: ["euh", "heu", "hum", "hm"], ordinary: ["ah"] },
  de: {
    held: ["äh", "ähm", "öh", "öhm", "hm"],
    ordinary: ["um", "er", "ah"],
  },
  it: { held: ["ehm", "uhm", "mm", "hm"], ordinary: ["ah", "eh"] },
};

/** A word's letters, without the punctuation a model writes around it. */
function bare(text: string) {
  return text
    .trim()
    .replace(/^[\p{P}\s]+|[\p{P}\s]+$/gu, "")
    .normalize("NFC");
}

/** Whether `word` is `filler`, its last letter held or not. */
function isHeld(word: string, filler: string) {
  return (
    word.startsWith(filler) &&
    [...word.slice(filler.length)].every(
      (letter) => letter === filler.slice(-1),
    )
  );
}

/**
 * Whether a transcript word is only a hesitation in one of `languages` and an
 * ordinary word in none of them. A question ("Hã?") is not a hesitation.
 */
export function isFillerWord(
  text: string,
  languages: readonly string[],
): boolean {
  if (/\?\s*$/u.test(text)) return false;
  const word = bare(text);
  if (!word) return false;
  // Lowercase, or with only its first letter capitalised: "UM" stays.
  const lower = word.toLowerCase();
  if (word !== lower && word.slice(1) !== lower.slice(1)) return false;
  const spoken = languages.flatMap(
    (language) => LANGUAGES[getBaseLanguageCode(language)] ?? [],
  );
  if (spoken.some(({ ordinary }) => ordinary.includes(lower))) return false;
  return spoken.some(
    ({ words, held }) =>
      words?.includes(lower) || held.some((filler) => isHeld(lower, filler)),
  );
}

export function withoutFillerWords<T extends { text: string }>(
  words: T[],
  languages: readonly string[],
): T[] {
  const kept = words.filter((word) => !isFillerWord(word.text, languages));
  // A segment that is only hesitations keeps them, so it doesn't vanish.
  return kept.length > 0 ? kept : words;
}
