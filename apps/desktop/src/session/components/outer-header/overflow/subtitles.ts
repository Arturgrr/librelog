// Cue text, timestamps, and the WebVTT voice tag follow Hex's subtitle export
// (src/control/transcript_cli.rs, MIT, Copyright (c) 2026 Christopher Langton).

export type SubtitleFormat = "srt" | "vtt";

type SubtitleWord = { text: string; start_ms: number; end_ms: number };

export type SubtitleSegment = {
  speaker: string | null;
  text: string;
  start_ms: number;
  end_ms: number;
  words?: SubtitleWord[];
};

type Cue = { speaker: string | null; text: string; start: number; end: number };

const MAX_CUE_MS = 7_000;
const MAX_LINE_CHARS = 42;
const MAX_CUE_CHARS = MAX_LINE_CHARS * 2;
const SENTENCE_END = /[.!?…]["')\]]*$/u;

/** `HH:MM:SS,mmm` (SRT) or `HH:MM:SS.mmm` (VTT); hours grow past 99. */
export function subtitleTime(ms: number, separator: "," | ".") {
  const total = Math.max(0, Math.round(ms));
  const pad = (value: number, size = 2) => String(value).padStart(size, "0");
  const hours = Math.floor(total / 3_600_000);
  const minutes = Math.floor(total / 60_000) % 60;
  const seconds = Math.floor(total / 1_000) % 60;
  return `${pad(hours)}:${pad(minutes)}:${pad(seconds)}${separator}${pad(total % 1_000, 3)}`;
}

// A cue's text must not hold a blank line or `-->`, which would end or break it.
function cueText(text: string) {
  return text.replace(/-->/gu, "->").replace(/\s+/gu, " ").trim();
}

/** Breaks `text` into at most two lines, at the space nearest its middle. */
function wrapLines(text: string) {
  if (text.length <= MAX_LINE_CHARS) return text;
  const middle = text.length / 2;
  let best = -1;
  for (let index = text.indexOf(" "); index !== -1; ) {
    if (best === -1 || Math.abs(index - middle) < Math.abs(best - middle)) {
      best = index;
    }
    index = text.indexOf(" ", index + 1);
  }
  return best === -1 ? text : `${text.slice(0, best)}\n${text.slice(best + 1)}`;
}

function fits(words: SubtitleWord[]) {
  const first = words[0];
  const last = words[words.length - 1];
  return (
    last.end_ms - first.start_ms <= MAX_CUE_MS &&
    cueText(words.map((word) => word.text).join("")).length <= MAX_CUE_CHARS
  );
}

function sentences(words: SubtitleWord[]) {
  const result: SubtitleWord[][] = [];
  let current: SubtitleWord[] = [];
  for (const word of words) {
    current.push(word);
    if (SENTENCE_END.test(word.text.trim())) {
      result.push(current);
      current = [];
    }
  }
  if (current.length > 0) result.push(current);
  return result;
}

/** Packs `units` into runs that each fit one cue, never splitting a unit. */
function pack(units: SubtitleWord[][]) {
  const runs: SubtitleWord[][] = [];
  let current: SubtitleWord[] = [];
  for (const unit of units) {
    if (current.length > 0 && !fits([...current, ...unit])) {
      runs.push(current);
      current = [];
    }
    current = [...current, ...unit];
  }
  if (current.length > 0) runs.push(current);
  return runs;
}

/**
 * A turn that fits one cue stays whole. A longer one splits at sentence
 * ends, and a sentence that alone is too long splits between words.
 */
function splitTurn(words: SubtitleWord[]) {
  if (fits(words)) return [words];
  return sentences(words).flatMap((sentence) =>
    fits(sentence) ? [sentence] : pack(sentence.map((word) => [word])),
  );
}

function toCues(segment: SubtitleSegment): Cue[] {
  const words = (segment.words ?? []).filter((word) => word.text.trim());
  if (words.length === 0) {
    return [
      {
        speaker: segment.speaker,
        text: cueText(segment.text),
        start: segment.start_ms,
        end: segment.end_ms,
      },
    ];
  }
  return pack(splitTurn(words)).map((run) => ({
    speaker: segment.speaker,
    text: cueText(run.map((word) => word.text).join("")),
    start: run[0].start_ms,
    end: run[run.length - 1].end_ms,
  }));
}

function escapeVtt(text: string) {
  return text
    .replace(/&/gu, "&amp;")
    .replace(/</gu, "&lt;")
    .replace(/>/gu, "&gt;");
}

/**
 * One cue per speaker turn, timed from the recording's start. Turns longer
 * than 7 seconds or two lines split at sentence ends; the speaker's name
 * leads each cue unless `speakers` is false.
 */
export function renderSubtitles(
  segments: SubtitleSegment[],
  format: SubtitleFormat,
  { speakers = true }: { speakers?: boolean } = {},
) {
  const separator = format === "srt" ? "," : ".";
  const cues = segments.flatMap(toCues).filter((cue) => cue.text);
  const blocks = cues.map((cue, index) => {
    const timing = `${subtitleTime(cue.start, separator)} --> ${subtitleTime(Math.max(cue.end, cue.start), separator)}`;
    const speaker = speakers ? cueText(cue.speaker ?? "") : "";
    if (format === "srt") {
      const text = wrapLines(speaker ? `${speaker}: ${cue.text}` : cue.text);
      return `${index + 1}\n${timing}\n${text}`;
    }
    const text = escapeVtt(wrapLines(cue.text));
    return `${timing}\n${speaker ? `<v ${escapeVtt(speaker)}>${text}` : text}`;
  });
  const body = blocks.map((block) => `${block}\n\n`).join("");
  return format === "vtt" ? `WEBVTT\n\n${body}` : body;
}
