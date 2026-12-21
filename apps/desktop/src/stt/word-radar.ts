import type { LiveTranscriptSegment } from "@anlg/plugin-transcription";

// A word said again within this window is the same moment of the conversation
// ("Ana, … Ana?"), not a new reason to interrupt.
export const WORD_RADAR_COOLDOWN_MS = 60_000;

/** The watched words saved in Settings: a JSON string list. */
export function parseWordRadarTerms(json: string): string[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  const seen = new Set<string>();
  const terms: string[] = [];
  for (const item of parsed) {
    if (typeof item !== "string") continue;
    const term = item.trim();
    const key = tokenize(term).join(" ");
    if (!key || seen.has(key)) continue;
    seen.add(key);
    terms.push(term);
  }
  return terms;
}

/** Comma- or line-separated text, as typed in Settings, as the saved list. */
export function wordRadarTermsFromText(text: string): string[] {
  return parseWordRadarTerms(JSON.stringify(text.split(/[,\n]/)));
}

// Case and accents are ignored so "joao" in a transcript still finds "João",
// since speech models spell names either way.
function tokenize(text: string): string[] {
  return text
    .normalize("NFD")
    .replace(/\p{Mn}/gu, "")
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);
}

/** The terms said in `text`, matched as whole words, in list order. */
export function findWordRadarTerms(text: string, terms: string[]): string[] {
  const words = tokenize(text);
  if (words.length === 0) return [];
  return terms.filter((term) => {
    const needle = tokenize(term);
    if (needle.length === 0 || needle.length > words.length) return false;
    for (let start = 0; start + needle.length <= words.length; start++) {
      if (needle.every((word, offset) => words[start + offset] === word)) {
        return true;
      }
    }
    return false;
  });
}

export type WordRadarHit = { term: string; text: string };

/**
 * Watches the live transcript of one meeting for the watched words. Only the
 * other side counts (the call audio, or a single mixed capture): hearing your
 * own name as you say it is no news. A segment grows as words arrive, so each
 * term is reported once per segment, and at most once a minute overall.
 */
export class WordRadar {
  private sessionId: string | null = null;
  private reported = new Map<string, Set<string>>();
  private lastHitAt = new Map<string, number>();

  scan(
    sessionId: string,
    segments: readonly LiveTranscriptSegment[],
    terms: string[],
    now: number,
  ): WordRadarHit[] {
    if (sessionId !== this.sessionId) {
      this.sessionId = sessionId;
      this.reported = new Map();
      this.lastHitAt = new Map();
    }
    if (terms.length === 0) return [];

    const hits: WordRadarHit[] = [];
    for (const segment of segments) {
      if (segment.key.channel === "DirectMic") continue;
      const found = findWordRadarTerms(segment.text, terms);
      if (found.length === 0) continue;
      let seen = this.reported.get(segment.id);
      if (!seen) {
        seen = new Set();
        this.reported.set(segment.id, seen);
      }
      for (const term of found) {
        if (seen.has(term)) continue;
        seen.add(term);
        const last = this.lastHitAt.get(term);
        if (last !== undefined && now - last < WORD_RADAR_COOLDOWN_MS) continue;
        this.lastHitAt.set(term, now);
        hits.push({ term, text: segment.text.trim() });
      }
    }
    return hits;
  }
}
