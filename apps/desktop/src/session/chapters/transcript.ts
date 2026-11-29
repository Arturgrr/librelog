import {
  commands as transcriptionCommands,
  type RenderedTranscriptSegment,
} from "@anlg/plugin-transcription";

import type { TranscriptLine } from "./rules";

import { liveQueryClient } from "~/db";

const SENTENCE_END = /[.!?。！？]["'”’)\]]*$/;

export async function loadChapterTranscript(sessionId: string) {
  const owner = await liveQueryClient.execute<{ owner_user_id: string }>(
    "SELECT owner_user_id FROM sessions WHERE id = ? LIMIT 1",
    [sessionId],
  );
  const result = await transcriptionCommands.renderSessionTranscript({
    session_id: sessionId,
    self_human_id: owner[0]?.owner_user_id || null,
  });
  if (result.status === "error") throw new Error(result.error);
  return chapterTranscript(result.data?.segments ?? []);
}

/**
 * Speaker turns for the live passes, and the same turns split at sentence
 * ends for the boundary pass, since a topic often changes inside one turn.
 */
export function chapterTranscript(segments: RenderedTranscriptSegment[]) {
  const turns: TranscriptLine[] = [];
  const sentences: TranscriptLine[] = [];
  for (const segment of segments) {
    if (segment.words.length === 0 || !segment.text.trim()) continue;
    turns.push({
      startMs: segment.start_ms,
      endMs: segment.end_ms,
      speaker: segment.speaker_label,
      text: segment.text.trim(),
    });
    let words: RenderedTranscriptSegment["words"] = [];
    const flush = () => {
      const text = words
        .map((word) => word.text)
        .join("")
        .trim();
      if (text) {
        sentences.push({
          startMs: words[0]!.start_ms,
          endMs: words[words.length - 1]!.end_ms,
          speaker: segment.speaker_label,
          text,
        });
      }
      words = [];
    };
    for (const word of segment.words) {
      words.push(word);
      if (SENTENCE_END.test(word.text.trim())) flush();
    }
    flush();
  }
  return { turns, sentences };
}
