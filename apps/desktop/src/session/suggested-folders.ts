import { generateText, type LanguageModel, Output } from "ai";
import { z } from "zod";
import { create } from "zustand";

import { liveQueryClient } from "~/db";
import { addSessionFolders, loadSessionFolders } from "~/folders/membership";
import { folderForTag, inFolder } from "~/folders/names";
import { loadFolderPaths } from "~/session/queries/folders";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";

const MAX_FOLDERS = 300;
const MAX_SUGGESTIONS = 4;
const MAX_SUMMARY_CHARS = 6_000;
const GENERATION_TIMEOUT_MS = 30_000;

const suggestionSchema = z.object({ folders: z.array(z.string()) });

/** The folders suggested for each note, until they are added or dismissed. */
export const useFolderSuggestions = create<{
  suggestions: Record<string, string[]>;
  suggest: (sessionId: string, folders: string[]) => void;
}>((set) => ({
  suggestions: {},
  suggest: (sessionId, folders) =>
    set((state) => ({
      suggestions: { ...state.suggestions, [sessionId]: folders },
    })),
}));

/** The model's folders that may be offered: valid, and new to the note. */
export function matchFolders(
  answer: readonly string[],
  {
    existing,
    current,
    allowNew,
  }: {
    existing: readonly string[];
    current: readonly string[];
    allowNew: boolean;
  },
): string[] {
  const folders = answer
    .map((name) => folderForTag(existing, name))
    .filter((path): path is string => path !== null)
    .filter((path) => allowNew || existing.includes(path))
    .filter((path) => !inFolder(current, path));
  return [...new Set(folders)].slice(0, MAX_SUGGESTIONS);
}

/**
 * After a summary, suggests folders for the note, or puts it in them when the
 * person chose that. Failures only skip it.
 */
export async function suggestMeetingFolders({
  model,
  sessionId,
  summary,
  signal,
}: {
  model: LanguageModel;
  sessionId: string;
  summary: string;
  signal?: AbortSignal;
}) {
  const settings = await getStoredSettingValues();
  if (!resolveConfigValue("summary_suggest_tags", settings)) return;
  const allowNew = resolveConfigValue("summary_suggest_new_tags", settings);
  const existing = await loadFolderPaths();
  if (existing.length === 0 && !allowNew) return;
  const [session] = await liveQueryClient.execute<{
    title: string;
  }>(`SELECT title FROM sessions WHERE id = ? AND deleted_at IS NULL`, [
    sessionId,
  ]);
  if (!session) return;
  const current = await loadSessionFolders(sessionId);

  const result = await generateText({
    model,
    system: `You file a meeting note into folders so the person can find it later. A note can be in several.

- Return at most ${MAX_SUGGESTIONS} folders that clearly fit the title and summary, or none.
- Prefer the most specific of the existing folders, written exactly as listed. A "/" separates a folder from its subfolder.
${
  allowNew
    ? `- When no existing folder fits, you may name a short new one, in the note's language, inside an existing folder when it belongs there.`
    : "- Never invent a folder."
}
- Skip the folders the note is already in.`,
    prompt: JSON.stringify({
      existing: existing.slice(0, MAX_FOLDERS),
      current,
      title: session.title,
      summary: summary.slice(0, MAX_SUMMARY_CHARS),
    }),
    output: Output.object({ schema: suggestionSchema }),
    maxRetries: 1,
    maxOutputTokens: 256,
    timeout: { totalMs: GENERATION_TIMEOUT_MS },
    abortSignal: signal,
  });
  const folders = matchFolders(result.output.folders, {
    existing,
    current,
    allowNew,
  });
  if (folders.length === 0 || signal?.aborted) return;
  if (resolveConfigValue("summary_accept_tags", settings)) {
    await addSessionFolders(sessionId, folders);
  } else {
    useFolderSuggestions.getState().suggest(sessionId, folders);
  }
}
