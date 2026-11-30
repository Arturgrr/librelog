import { t } from "@lingui/core/macro";

import { formatTranscriptExportSegments } from "./export-data";

type CopySegment = {
  speaker: string | null;
  words: { text: string; start_ms: number; end_ms: number }[];
};

const wordKey = (word: CopySegment["words"][number]) =>
  `${word.start_ms}:${word.end_ms}:${word.text}`;

/**
 * The transcript's words not in `copied`, keeping each segment's speaker,
 * and every word copied once these are. Words are known by their times and
 * text rather than their position, so a final from the other channel that
 * lands before words already copied is still new, and nothing is repeated.
 */
export function takeTranscriptSince(
  segments: CopySegment[],
  copied: ReadonlySet<string>,
): { text: string; copied: Set<string> } {
  const next = new Set(copied);
  const remaining: { speaker: string | null; text: string }[] = [];

  for (const segment of segments) {
    const text = segment.words
      .filter((word) => {
        const key = wordKey(word);
        if (next.has(key)) return false;
        next.add(key);
        return true;
      })
      .map((word) => word.text)
      .join("")
      .trim();
    if (text) {
      remaining.push({ speaker: segment.speaker, text });
    }
  }

  return { text: formatTranscriptExportSegments(remaining), copied: next };
}

export function formatAgentPrompt(transcript: string) {
  const instructions = t`I'm in a meeting that is still going on. Below is the transcript so far, with speakers labeled. Summarize what has been discussed, list decisions, open questions and action items with their owners, and suggest what I could say or ask next. Answer in the language of the transcript.`;
  return `${instructions}\n\n<transcript>\n${transcript}\n</transcript>`;
}
