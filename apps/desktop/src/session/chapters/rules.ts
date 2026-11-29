// Live meeting chapters, ported from Hex's `src/meeting/chapters.rs` (MIT, see
// THIRD_PARTY_NOTICES.md). While a meeting records, the model reads each ~3
// minutes of new transcript and names its topic; these rules decide when a
// pass runs and when a named topic opens a chapter. After Stop, one call per
// boundary labels the lines around it and the boundary moves to the line
// where the topic begins.

export const PASS_INTERVAL_MS = 180_000;
export const MIN_NEW_WORDS = 40;
const RETRY_MS = 60_000;
const MAX_RETRY_MS = 5 * 60_000;
export const PROMPT_CHARS = 3_600;
// A chapter lasts at least this long, and a new one must be heard on two
// passes in a row.
export const MIN_CHAPTER_MS = 90_000;
// A name sharing more than this share of its words with the names heard in
// the current chapter is the same topic, whatever the model said.
const SAME_TOPIC_OVERLAP = 0.5;
const HEARD_TOPICS = 3;
export const MAX_CHAPTERS = 24;
const MAX_TOPIC_WORDS = 6;
const MAX_SUMMARY_CHARS = 160;
const MAX_TERMS = 30;

const REFINE_SPAN_MS = PASS_INTERVAL_MS;
const REFINE_LINE_CHARS = 240;
export const REFINE_EXCERPT_CHARS = 6_000;

export const PASS_INSTRUCTIONS =
  "You split a meeting in progress into chapters by topic. Each transcript line starts with [mm:ss] and the speaker. Name what most of the new lines are about in two to five words, judging them on their own, and say what they cover in one short sentence. Then say whether they are still about the current chapter named after them. Small talk, tangents, and follow-up questions on the same subject stay in the current chapter. Use only what the transcript says; never invent names, dates, or numbers. You MUST name chapters and write their summaries in the language spoken in the transcript, even though these instructions are in English; never translate them.";

export const REFINE_INSTRUCTIONS =
  "You find where a finished meeting changed topic. Each line starts with an L number, [mm:ss], and the speaker. The lines run from the end of the chapter before into the chapter after. List the L number of every line about the chapter after, including the line that introduces it. Use only L numbers shown. The transcript may be in a language other than English; that never changes which L numbers you list.";

export type Chapter = { title: string; summary: string; startMs: number };

export type TranscriptLine = {
  startMs: number;
  endMs: number;
  speaker: string;
  text: string;
};

export type GeneratedChapter = {
  title: string;
  summary: string;
  sameTopic: boolean;
};

export type Chaptering = {
  chapters: Chapter[];
  // The latest names reported while the current chapter was current.
  heard: string[];
  // A different topic heard on the last pass, opened as a chapter when the
  // next pass also departs from the current one.
  pending: Chapter | null;
  // The meeting timeline through which the transcript has been read.
  coveredMs: number;
};

export type PassWindow = {
  text: string;
  // Backlog older than the prompt budget was skipped.
  skipped: boolean;
  // The first new line's start: where a chapter opened here begins.
  startMs: number;
  endMs: number;
};

export type PassPlan = { retryAtMs: number; failures: number };

export function startChaptering(
  chapters: Chapter[] = [],
  coveredMs = 0,
): Chaptering {
  const current = chapters[chapters.length - 1];
  return {
    chapters,
    heard: current ? [current.title] : [],
    pending: null,
    coveredMs,
  };
}

/**
 * Folds one pass in. The first name opens the first chapter at the meeting's
 * start, or, in a meeting resumed with transcript but no chapters, where the
 * new transcript starts. Later, a pass departs unless its name stays in the current chapter;
 * a departure opens a chapter, named and dated by the first pass away, only
 * when the next pass departs too and the current chapter has had its minimum
 * length.
 */
export function mergePass(
  state: Chaptering,
  generated: GeneratedChapter,
  window: Pick<PassWindow, "startMs" | "endMs">,
): { state: Chaptering; changed: boolean } {
  const title = cleanTopic(generated.title);
  const summary = cleanSummary(generated.summary);
  let next = markRead(state, window);
  if (!title) return { state: next, changed: false };

  if (next.chapters.length === 0) {
    const startMs = state.coveredMs > 0 ? window.startMs : 0;
    return {
      state: open(next, { title, summary, startMs }),
      changed: true,
    };
  }
  if (stays(next.heard, title, generated.sameTopic)) {
    return {
      state: { ...remember(next, title), pending: null },
      changed: false,
    };
  }

  const departure = { title, summary, startMs: window.startMs };
  const pending = next.pending;
  if (pending && canOpen(next, pending)) {
    // A pass naming yet another topic still confirms that the current
    // chapter ended, and waits for its own confirmation.
    const continues = overlap(title, [pending.title]) > SAME_TOPIC_OVERLAP;
    next = open(next, pending);
    next = continues ? remember(next, title) : { ...next, pending: departure };
    return { state: next, changed: true };
  }
  return { state: { ...next, pending: departure }, changed: false };
}

/** Counts a window as read without a decision. */
export function markRead(
  state: Chaptering,
  window: Pick<PassWindow, "endMs">,
): Chaptering {
  return { ...state, coveredMs: Math.max(state.coveredMs, window.endMs) };
}

/**
 * At Stop, opens a departure still waiting for its second pass: the meeting
 * ended before one could confirm it.
 */
export function closeChaptering(state: Chaptering): {
  state: Chaptering;
  changed: boolean;
} {
  const pending = state.pending;
  if (pending && state.chapters.length > 0 && canOpen(state, pending)) {
    return { state: open(state, pending), changed: true };
  }
  return { state: { ...state, pending: null }, changed: false };
}

function canOpen(state: Chaptering, pending: Chapter) {
  const currentStart = state.chapters[state.chapters.length - 1]?.startMs ?? 0;
  return (
    state.chapters.length < MAX_CHAPTERS &&
    pending.startMs >= currentStart + MIN_CHAPTER_MS
  );
}

function open(state: Chaptering, chapter: Chapter): Chaptering {
  return {
    ...state,
    chapters: [...state.chapters, chapter],
    heard: [chapter.title],
    pending: null,
  };
}

function remember(state: Chaptering, title: string): Chaptering {
  return { ...state, heard: [...state.heard, title].slice(-HEARD_TOPICS) };
}

// Most of the name's words were in a name heard in this chapter, or the model
// said so and the name shares at least one of those words. The model's flag
// alone is not enough; it calls an unrelated name the same topic too often.
function stays(heard: string[], title: string, sameTopic: boolean) {
  const known = overlap(title, heard);
  return known > SAME_TOPIC_OVERLAP || (sameTopic && known > 0);
}

// The share of `title`'s words found in `names`; a name without content
// words counts as entirely known.
function overlap(title: string, names: string[]) {
  const words = contentWords(title);
  if (words.size === 0) return 1;
  const known = new Set(names.flatMap((name) => [...contentWords(name)]));
  let shared = 0;
  for (const word of words) if (known.has(word)) shared += 1;
  return shared / words.size;
}

/** Whether a pass is due: enough new meeting time and words, past any back-off. */
export function passDue(
  plan: PassPlan,
  state: Chaptering,
  timelineMs: number,
  freshWords: number,
) {
  return (
    timelineMs >= plan.retryAtMs &&
    freshWords >= MIN_NEW_WORDS &&
    timelineMs >= state.coveredMs + PASS_INTERVAL_MS
  );
}

/** Failures back off by a minute of meeting time per consecutive failure. */
export function recordPass(
  plan: PassPlan,
  succeeded: boolean,
  timelineMs: number,
): PassPlan {
  if (succeeded) return { retryAtMs: 0, failures: 0 };
  const failures = plan.failures + 1;
  return {
    failures,
    retryAtMs: timelineMs + Math.min(RETRY_MS * failures, MAX_RETRY_MS),
  };
}

export function countFreshWords(lines: TranscriptLine[], coveredMs: number) {
  return lines
    .filter((line) => line.endMs > coveredMs)
    .reduce((sum, line) => sum + wordCount(line.text), 0);
}

/** The newest transcript after `coveredMs` that fits in `maxChars`. */
export function passWindow(
  lines: TranscriptLine[],
  coveredMs: number,
  maxChars = PROMPT_CHARS,
): PassWindow | null {
  const fresh = lines
    .filter((line) => line.endMs > coveredMs && line.text.trim())
    .sort((left, right) => left.startMs - right.startMs);
  if (fresh.length === 0) return null;
  const kept: TranscriptLine[] = [];
  let used = 0;
  for (const line of [...fresh].reverse()) {
    const cost = line.text.length + 16;
    if (used + cost > maxChars && kept.length > 0) break;
    used += cost;
    kept.unshift(line);
  }
  return {
    text: kept
      .map(
        (line) =>
          `[${formatTimestamp(line.startMs)}] ${line.speaker}: ${truncateWords(line.text.trim(), maxChars)}`,
      )
      .join("\n"),
    skipped: kept.length < fresh.length,
    startMs: fresh[0]!.startMs,
    endMs: Math.max(...fresh.map((line) => line.endMs)),
  };
}

/**
 * The vocabulary, only the new transcript, then the current chapter's name,
 * so the model names the new lines before it compares them.
 */
export function passPrompt(
  window: PassWindow,
  current: string | undefined,
  terms: string[],
) {
  return [
    vocabularyLine(terms),
    "New transcript:\n",
    window.skipped ? "[…]\n" : "",
    window.text,
    `\n\nCurrent chapter: ${current ?? "none yet"}`,
  ].join("");
}

function vocabularyLine(terms: string[]) {
  const kept = terms
    .map((term) => term.split(/\s+/).filter(Boolean).join(" "))
    .filter(Boolean)
    .slice(0, MAX_TERMS)
    .map((term) => [...term].slice(0, 40).join(""));
  return kept.length > 0
    ? `Names and terms that may appear: ${kept.join(", ")}\n\n`
    : "";
}

type NumberedLine = { number: number; startMs: number; text: string };

export type RefineSection = { chapter: number; lines: NumberedLine[] };

/**
 * For each chapter after the first, the lines within a pass interval of its
 * live start, after the previous chapter's start and before the next one's,
 * nearest first within `maxChars`.
 */
export function refineSections(
  lines: TranscriptLine[],
  chapters: Chapter[],
  maxChars = REFINE_EXCERPT_CHARS,
): RefineSection[] {
  const sorted = lines
    .filter((line) => line.text.trim())
    .sort((left, right) => left.startMs - right.startMs);
  const sections: RefineSection[] = [];
  for (let chapter = 1; chapter < chapters.length; chapter++) {
    const live = chapters[chapter]!.startMs;
    const after = chapters[chapter - 1]!.startMs;
    const before = chapters[chapter + 1]?.startMs ?? Infinity;
    const candidates = sorted
      .map((line, index) => ({ line, number: index + 1 }))
      .filter(
        ({ line }) =>
          line.startMs > after &&
          line.startMs < before &&
          line.startMs + REFINE_SPAN_MS >= live &&
          line.startMs <= live + REFINE_SPAN_MS,
      )
      .map(({ line, number }) => ({
        number,
        startMs: line.startMs,
        text: `L${number} [${formatTimestamp(line.startMs)}] ${line.speaker}: ${truncateWords(line.text.trim(), REFINE_LINE_CHARS)}`,
      }))
      .sort(
        (left, right) =>
          Math.abs(left.startMs - live) - Math.abs(right.startMs - live),
      );
    const kept: NumberedLine[] = [];
    let used = 0;
    for (const line of candidates) {
      if (used + line.text.length + 1 > maxChars && kept.length > 0) break;
      used += line.text.length + 1;
      kept.push(line);
    }
    kept.sort((left, right) => left.number - right.number);
    if (kept.length > 0) sections.push({ chapter, lines: kept });
  }
  return sections;
}

export function refinePrompt(
  section: RefineSection,
  chapters: Chapter[],
  terms: string[],
) {
  const describe = (chapter: Chapter) =>
    chapter.summary ? `${chapter.title} (${chapter.summary})` : chapter.title;
  return [
    vocabularyLine(terms),
    `Chapter before: ${describe(chapters[section.chapter - 1]!)}\n`,
    `Chapter after: ${describe(chapters[section.chapter]!)}\n\nLines:\n`,
    ...section.lines.map((line) => `${line.text}\n`),
  ].join("");
}

/**
 * Where a section's chapter starts, given the L numbers the model said are
 * about it: the split that disagrees with the fewest of those labels, nearest
 * the live boundary on a tie, and only after `afterMs`. The labels must cover
 * at least half the lines from the live boundary on, which the live passes
 * already judged to be the chapter after; otherwise the answer is ignored.
 * `null` keeps the live boundary.
 */
export function refinedStart(
  section: RefineSection,
  aboutNext: number[],
  liveMs: number,
  afterMs: number,
): number | null {
  const about = new Set(aboutNext);
  const labels = section.lines.map((line) => about.has(line.number));
  let live = section.lines.findIndex((line) => line.startMs >= liveMs);
  if (live < 0) live = section.lines.length;
  const confirmed = labels.slice(live).filter(Boolean).length;
  if (confirmed === 0 || confirmed * 2 < labels.length - live) return null;

  const disagreements = (split: number) =>
    labels.slice(0, split).filter(Boolean).length +
    labels.slice(split).filter((label) => !label).length;
  let best: number | null = null;
  for (let index = 0; index < section.lines.length; index++) {
    if (section.lines[index]!.startMs <= afterMs) continue;
    if (
      best === null ||
      disagreements(index) < disagreements(best) ||
      (disagreements(index) === disagreements(best) &&
        Math.abs(index - live) < Math.abs(best - live))
    ) {
      best = index;
    }
  }
  if (best === null || disagreements(best) >= disagreements(live)) return null;
  return section.lines[best]!.startMs;
}

export function formatTimestamp(ms: number) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total / 60) % 60;
  const seconds = String(total % 60).padStart(2, "0");
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, "0")}:${seconds}`
    : `${String(minutes).padStart(2, "0")}:${seconds}`;
}

function cleanTopic(topic: string) {
  const words = topic
    .replace(/[*#_`"“”]/g, "")
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, MAX_TOPIC_WORDS);
  return words.join(" ").replace(/[.:;,]+$/, "");
}

function cleanSummary(summary: string) {
  const text = summary
    .split(/\s+/)
    .filter(Boolean)
    .join(" ")
    .replace(/^["“”]+|["“”]+$/g, "");
  return truncateWords(text, MAX_SUMMARY_CHARS);
}

const STOP_WORDS = new Set([
  "the",
  "and",
  "for",
  "with",
  "about",
  "from",
  "that",
  "this",
  "into",
  "their",
  "our",
  "your",
  "are",
  "was",
  "will",
  "its",
  "discussion",
  "talk",
  "meeting",
  "review",
  "update",
]);

function contentWords(text: string) {
  const words = new Set<string>();
  for (const raw of text.split(/[^\p{L}\p{N}]+/u)) {
    if ([...raw].length < 3) continue;
    let word = raw.toLowerCase();
    if (word.endsWith("s") && [...word].length >= 4) word = word.slice(0, -1);
    if (!STOP_WORDS.has(word)) words.add(word);
  }
  return words;
}

// Chinese and Japanese run words together; two characters count as a word.
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/gu;

function wordCount(text: string) {
  const unspaced = text.match(UNSPACED)?.length ?? 0;
  const spaced = text
    .replace(UNSPACED, " ")
    .split(/\s+/)
    .filter((token) => /[\p{L}\p{N}]/u.test(token));
  return spaced.length + Math.floor(unspaced / 2);
}

function truncateWords(text: string, maxChars: number) {
  if (text.length <= maxChars) return text;
  const head = text.slice(0, maxChars);
  const space = head.lastIndexOf(" ");
  const cut = space > 0 ? head.slice(0, space) : head;
  return `${cut.replace(/[,;:.]+$/, "")}…`;
}
