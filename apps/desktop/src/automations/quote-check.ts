import levenshtein from "js-levenshtein-esm";

import type { SessionContentSnapshot } from "~/session/content-queries";

/**
 * Where a fact's quote was found: in what was said or written in the meeting,
 * only in the AI's summary of it, or nowhere.
 */
export type QuoteCheck = "found" | "summary_only" | "not_found";

export type CheckedQuote = {
  check: QuoteCheck;
  /** When in the recording it was said; unset for a note. */
  quoteMs?: number;
};

type Token = { text: string; ms?: number };

/** The share of a quote's words that must be there, in order. */
const MIN_MATCH = 0.8;
/** Shorter quotes say too little to forgive a wrong word. */
const EXACT_BELOW_WORDS = 5;

/** Looks for `quote` in the meeting it is said to come from, without AI. */
export function checkQuote(
  quote: string,
  meeting: Pick<
    SessionContentSnapshot,
    "transcripts" | "rawMarkdown" | "enhancedNotes"
  >,
): CheckedQuote {
  const wanted = tokens(quote).map((token) => token.text);
  if (wanted.length === 0) return { check: "summary_only" };

  // The recording's timeline starts with its first transcript.
  const startedAt = Math.min(
    ...meeting.transcripts.map((transcript) => transcript.started_at),
  );
  for (const transcript of meeting.transcripts) {
    const offset = transcript.started_at - startedAt;
    const said = transcript.words.flatMap((word) =>
      tokens(word.text ?? "", word.start_ms ?? undefined),
    );
    const at = findQuote(wanted, said);
    if (at !== null) {
      const { ms } = said[at];
      return {
        check: "found",
        quoteMs: ms === undefined ? undefined : ms + offset,
      };
    }
  }
  const written = [
    meeting.rawMarkdown,
    ...meeting.transcripts.map((transcript) => transcript.memo),
  ];
  if (written.some((text) => findQuote(wanted, tokens(text ?? "")) !== null)) {
    return { check: "found" };
  }
  return {
    check: meeting.enhancedNotes.some(
      (note) => findQuote(wanted, tokens(note.markdown)) !== null,
    )
      ? "summary_only"
      : "not_found",
  };
}

// Letters and numbers only, without case or accents. Scripts written without
// spaces count each character as a word.
function tokens(text: string, ms?: number): Token[] {
  return (
    text
      .normalize("NFKD")
      .replace(/\p{M}/gu, "")
      .toLowerCase()
      .replace(/(\p{L})['’](\p{L})/gu, "$1$2")
      .match(
        /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}]|[\p{L}\p{N}]+/gu,
      ) ?? []
  ).map((token) => ({ text: token, ms }));
}

/** The index in `source` where `quote` starts, or null. */
function findQuote(quote: string[], source: Token[]): number | null {
  const needed =
    quote.length < EXACT_BELOW_WORDS
      ? quote.length
      : Math.ceil(quote.length * MIN_MATCH);
  // Room for the fillers a model leaves out of what it copies.
  const reach = quote.length + Math.ceil(quote.length / 3);

  const wordAt = new Map<string, number[]>();
  const alike = (text: string) => {
    let indexes = wordAt.get(text);
    if (!indexes) {
      indexes = quote.flatMap((word, index) =>
        sameWord(word, text) ? [index] : [],
      );
      wordAt.set(text, indexes);
    }
    return indexes;
  };
  const hits = source.map((token) => alike(token.text));

  let inWindow = 0;
  for (let end = 0; end < source.length; end++) {
    if (hits[end].length > 0) inWindow++;
    const start = end - reach + 1;
    if (start > 0 && hits[start - 1].length > 0) inWindow--;
    const full = start >= 0 || end === source.length - 1;
    if (!full || inWindow < needed) continue;

    const from = Math.max(start, 0);
    const match = longestInOrder(quote.length, hits.slice(from, end + 1));
    if (match.length < needed) continue;
    const matched = new Set(match.map(({ word }) => word));
    // A number that is not there makes it another statement.
    if (quote.some((word, index) => isNumber(word) && !matched.has(index))) {
      continue;
    }
    return from + match[0].offset;
  }
  return null;
}

function sameWord(left: string, right: string): boolean {
  if (left === right) return true;
  if (isNumber(left) || isNumber(right)) return false;
  const length = Math.min(left.length, right.length);
  return length >= 5 && levenshtein(left, right) <= (length >= 9 ? 2 : 1);
}

const isNumber = (text: string) => /\p{N}/u.test(text);

function longestInOrder(words: number, hits: number[][]) {
  const lengths = Array.from(
    { length: hits.length + 1 },
    () => new Uint16Array(words + 1),
  );
  for (let i = hits.length - 1; i >= 0; i--) {
    for (let j = words - 1; j >= 0; j--) {
      lengths[i][j] = hits[i].includes(j)
        ? lengths[i + 1][j + 1] + 1
        : Math.max(lengths[i + 1][j], lengths[i][j + 1]);
    }
  }
  const match: Array<{ word: number; offset: number }> = [];
  let i = 0;
  let j = 0;
  while (i < hits.length && j < words) {
    if (hits[i].includes(j)) {
      match.push({ word: j++, offset: i++ });
    } else if (lengths[i + 1][j] >= lengths[i][j + 1]) {
      i++;
    } else {
      j++;
    }
  }
  return match;
}
