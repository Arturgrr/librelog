/**
 * Hesitations a speech model writes down verbatim ("um", "uhh", "hã"), hidden
 * from a meeting transcript when the person chooses. The same sounds the
 * dictation leaves out: only sounds that are never words, so "er" and "é"
 * the verb, "tipo", "então" or "like" always stay.
 */

/** Exactly these words. */
const WORDS = new Set(["erm", "er", "ãh", "ahn", "ãhn"]);

/** These words, their last letter held as long as the speaker held it. */
const HELD = [
  "um",
  "uh",
  "ah",
  "éé",
  "hã",
  "hum",
  "hm",
  "eh",
  "ehm",
  "em",
  "mm",
  "euh",
  "heu",
];

const HELD_PATTERN = new RegExp(
  `^(?:${HELD.map((word) => `${word.slice(0, -1)}${word.slice(-1)}+`).join("|")})$`,
  "u",
);

/** A word's letters, without the punctuation a model writes around it. */
function bare(text: string) {
  return text
    .trim()
    .replace(/^[\p{P}\s]+|[\p{P}\s]+$/gu, "")
    .normalize("NFC");
}

/** Whether a transcript word is only a hesitation. A question ("Hã?") is not. */
export function isFillerWord(text: string): boolean {
  if (/\?\s*$/u.test(text)) return false;
  const word = bare(text);
  if (!word) return false;
  // Lowercase, or with only its first letter capitalised: "UM" stays.
  const lower = word.toLowerCase();
  if (word !== lower && word.slice(1) !== lower.slice(1)) return false;
  return WORDS.has(lower) || HELD_PATTERN.test(lower);
}

export function withoutFillerWords<T extends { text: string }>(
  words: T[],
): T[] {
  const kept = words.filter((word) => !isFillerWord(word.text));
  // A segment that is only hesitations keeps them, so it doesn't vanish.
  return kept.length > 0 ? kept : words;
}
