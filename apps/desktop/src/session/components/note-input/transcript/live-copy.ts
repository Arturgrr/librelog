import { t } from "@lingui/core/macro";

import { formatTranscriptExportSegments } from "./export-data";

type CopySegment = { speaker: string | null; words: { text: string }[] };

/**
 * The transcript after the first `copiedWordCount` words, keeping each
 * segment's speaker; a segment cut by the last copy keeps its tail.
 */
export function takeTranscriptSince(
  segments: CopySegment[],
  copiedWordCount: number,
): { text: string; wordCount: number } {
  let skip = copiedWordCount;
  let wordCount = 0;
  const remaining: { speaker: string | null; text: string }[] = [];

  for (const segment of segments) {
    wordCount += segment.words.length;
    const words = segment.words.slice(Math.min(skip, segment.words.length));
    skip = Math.max(0, skip - segment.words.length);
    const text = words
      .map((word) => word.text)
      .join("")
      .trim();
    if (text) {
      remaining.push({ speaker: segment.speaker, text });
    }
  }

  return { text: formatTranscriptExportSegments(remaining), wordCount };
}

export function formatAgentPrompt(transcript: string) {
  const instructions = t`I'm in a meeting that is still going on. Below is the transcript so far, with speakers labeled. Summarize what has been discussed, list decisions, open questions and action items with their owners, and suggest what I could say or ask next. Answer in the language of the transcript.`;
  return `${instructions}\n\n<transcript>\n${transcript}\n</transcript>`;
}
