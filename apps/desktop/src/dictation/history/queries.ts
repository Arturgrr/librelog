import { t } from "@lingui/core/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRef } from "react";

import { commands as dictation } from "@anlg/plugin-dictation";

import {
  DICTATION_COLUMNS,
  type DictationEntry,
  type DictationRow,
  mapDictationRow,
  replaceDictationText,
} from "./store";

import { useLiveQuery } from "~/db";
import { rankStoredDictationKeywords } from "~/dictation/learning";
import {
  prepareTranscriptionTarget,
  type TranscriptionTarget,
  useTranscriptionTargets,
} from "~/stt/transcription-targets";
import { useRunBatch } from "~/stt/useRunBatch";

const EMPTY: DictationEntry[] = [];

/** Pinned first, then newest first, `limit` at a time; the search matches the texts, the app and the model. */
export function useDictationHistory(search: string, limit: number) {
  const needle = search.trim().toLowerCase();
  const { data } = useLiveQuery<DictationRow, DictationEntry[]>({
    sql: `
      SELECT ${DICTATION_COLUMNS}
      FROM dictation_history
      WHERE ? = '' OR instr(lower(
        raw_text || char(10) || final_text || char(10) ||
        COALESCE(target_app_name, '') || char(10) || COALESCE(model, '')
      ), ?) > 0
      ORDER BY pinned DESC, created_at DESC, id DESC
      LIMIT ?
    `,
    params: [needle, needle, limit + 1],
    mapRows: (rows) => rows.map(mapDictationRow),
  });
  // Keep showing the last rows while a new search or page loads.
  const held = useRef<DictationEntry[] | undefined>(undefined);
  if (data !== undefined) held.current = data;
  const entries = data ?? held.current;

  return {
    entries: entries?.slice(0, limit) ?? EMPTY,
    hasMore: (entries?.length ?? 0) > limit,
    isLoading: entries === undefined,
  };
}

export function useDictationEntry(id: string | null): DictationEntry | null {
  const { data = null } = useLiveQuery<DictationRow, DictationEntry | null>({
    sql: `SELECT ${DICTATION_COLUMNS} FROM dictation_history WHERE id = ?`,
    params: [id ?? ""],
    enabled: id !== null,
    mapRows: ([row]) => (row ? mapDictationRow(row) : null),
  });
  return id === null ? null : data;
}

export function useDictationsByIds(ids: string[]): DictationEntry[] {
  const { data = EMPTY } = useLiveQuery<DictationRow, DictationEntry[]>({
    sql: `
      SELECT ${DICTATION_COLUMNS} FROM dictation_history
      WHERE id IN (SELECT value FROM json_each(?))
    `,
    params: [JSON.stringify(ids)],
    enabled: ids.length > 0,
    mapRows: (rows) => rows.map(mapDictationRow),
  });
  return ids.length > 0 ? data : EMPTY;
}

/**
 * The models a kept recording can be transcribed with, in the languages
 * dictation transcribes or `language` when one is chosen for this run.
 */
export const useRetranscriptionModels = useTranscriptionTargets;

function wordsToText(words: { text: string; start_ms: number }[]) {
  return words
    .slice()
    .sort((a, b) => a.start_ms - b.start_ms)
    .map((word) => word.text)
    .join("")
    .replace(/\s+/gu, " ")
    .trim();
}

/**
 * Transcribes an entry's kept audio again with `model`, through the batch
 * path dictation uses, in `language` when one is chosen for this run.
 */
export function useRetranscribe() {
  const sessionId = useRef(`dictation-history-${crypto.randomUUID()}`).current;
  const runBatch = useRunBatch(sessionId);
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: async ({
      entry,
      model,
      language,
    }: {
      entry: DictationEntry;
      model: TranscriptionTarget;
      language?: string;
    }) => {
      if (!entry.audioPath) throw new Error(t`This dictation has no audio.`);
      const path = await dictation.historyAudioPath(entry.audioPath);
      if (path.status === "error") {
        throw new Error(t`The audio of this dictation is no longer available.`);
      }
      let text = "";
      const target = await prepareTranscriptionTarget(model);
      const used = await runBatch(path.data, {
        provider: model.provider,
        model: model.model,
        baseUrl: target.baseUrl,
        apiKey: model.apiKey,
        deferAudioFinalization: true,
        notifyOnCompletion: false,
        numSpeakers: 1,
        languages: language ? [language] : undefined,
        keywords: await rankStoredDictationKeywords("speech"),
        handlePersist: (words) => {
          text = wordsToText(words);
        },
      }).finally(async () => {
        await target.restore();
        await queryClient.invalidateQueries({ queryKey: ["stt-connection"] });
      });
      if (!text) throw new Error(t`No speech detected. Please try again.`);
      await replaceDictationText(entry.id, {
        text,
        provider: used.provider,
        model: used.model,
        language: language ?? entry.language,
      });
      return text;
    },
  });
}
