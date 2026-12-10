import { useMemo } from "react";

import type { JSONContent } from "@anlg/editor/note";
import {
  commands as transcriptionCommands,
  type FuzzySensitivity,
  type StoredSpeakerHint,
  type StoredTranscriptWord,
  type VocabularyEntry,
} from "@anlg/plugin-transcription";

import { fuzzySensitivity } from "~/dictation/refine";
import { useConfigValue } from "~/shared/config";
import { parseDictionaryEntries } from "~/stt/keywords";
import { getTranscriptRecord, replaceTranscriptWords } from "~/stt/queries";
import type { SpeakerHintWithId, WordWithId } from "~/stt/types";

export type MeetingSpelling = {
  vocabulary: VocabularyEntry[];
  fuzzy: FuzzySensitivity;
};

/**
 * The Dictionary a meeting's transcript and summary are spelled with, or
 * null while "Fix misheard spellings in meetings" is off.
 */
export function meetingSpelling(values: {
  personalization_dictionary_meetings?: unknown;
  personalization_dictionary_terms?: unknown;
  personalization_dictionary_sounds_like?: unknown;
  personalization_dictionary_fuzzy?: unknown;
}): MeetingSpelling | null {
  if (values.personalization_dictionary_meetings !== true) return null;
  const vocabulary = parseDictionaryEntries(
    values.personalization_dictionary_terms,
    values.personalization_dictionary_sounds_like,
  );
  if (vocabulary.length === 0) return null;
  return {
    vocabulary,
    fuzzy: fuzzySensitivity(values.personalization_dictionary_fuzzy),
  };
}

export function useMeetingSpelling() {
  const meetings = useConfigValue("personalization_dictionary_meetings");
  const terms = useConfigValue("personalization_dictionary_terms");
  const soundsLike = useConfigValue("personalization_dictionary_sounds_like");
  const fuzzy = useConfigValue("personalization_dictionary_fuzzy");
  return useMemo(
    () =>
      meetingSpelling({
        personalization_dictionary_meetings: meetings,
        personalization_dictionary_terms: terms,
        personalization_dictionary_sounds_like: soundsLike,
        personalization_dictionary_fuzzy: fuzzy,
      }),
    [meetings, terms, soundsLike, fuzzy],
  );
}

/**
 * A live transcript as a saved transcription would spell it: the words keep
 * their timings, and a run written as one term becomes one word.
 */
export async function spellLiveTranscript(
  transcriptId: string,
  spelling: MeetingSpelling,
) {
  const record = await getTranscriptRecord(transcriptId);
  if (!record?.words.length) return;
  const result = await transcriptionCommands.spellMeetingWords(
    {
      words: record.words as StoredTranscriptWord[],
      hints: record.speakerHints as StoredSpeakerHint[],
    },
    spelling.vocabulary,
    spelling.fuzzy,
  );
  if (result.status === "error") throw new Error(result.error);
  const spelled = new Map(result.data.words.map((word) => [word.id, word]));
  const words = record.words.flatMap((word): WordWithId[] => {
    const next = spelled.get(word.id);
    if (!next) return [];
    return [
      {
        ...word,
        text: next.text ?? word.text,
        end_ms: next.end_ms ?? word.end_ms,
      },
    ];
  });
  const changed =
    words.length !== record.words.length ||
    words.some((word, index) => word.text !== record.words[index]!.text);
  if (!changed) return;
  await replaceTranscriptWords({
    transcriptId,
    read: record.words,
    words,
    speakerHints: record.speakerHints.filter(
      (hint: SpeakerHintWithId) => !hint.word_id || spelled.has(hint.word_id),
    ),
  });
}

/** A summary document with the Dictionary's terms spelled exactly outside code. */
export async function spellSummary(
  document: JSONContent,
  spelling: MeetingSpelling,
): Promise<JSONContent> {
  const nodes: JSONContent[] = [];
  const collect = (node: JSONContent, inCode: boolean) => {
    const code = inCode || node.type === "codeBlock";
    if (
      node.type === "text" &&
      node.text &&
      !code &&
      !node.marks?.some((mark) => mark.type === "code")
    ) {
      nodes.push(node);
    }
    node.content?.forEach((child) => collect(child, code));
  };
  collect(document, false);
  if (nodes.length === 0) return document;

  const result = await transcriptionCommands.spellMeetingText(
    nodes.map((node) => node.text!),
    spelling.vocabulary,
    spelling.fuzzy,
  );
  if (result.status === "error") throw new Error(result.error);
  nodes.forEach((node, index) => {
    node.text = result.data[index] ?? node.text;
  });
  return document;
}
