import { generateText, type LanguageModel, Output } from "ai";
import { z } from "zod";
import { create } from "zustand";

import { liveQueryClient } from "~/db";
import { normalizeFolderPath } from "~/session/folders";
import { loadFolderPaths } from "~/session/queries/folders";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";
import { loadTeams, teamOfFolder } from "~/spaces/queries";

const MAX_FOLDERS = 200;
const MAX_SUMMARY_CHARS = 6_000;
const GENERATION_TIMEOUT_MS = 30_000;

const SYSTEM_PROMPT = `You file a meeting into one of the person's existing folders.

- Pick the folder whose name best fits the meeting's title and summary, written exactly as listed.
- Return null when no folder clearly fits. Never invent a folder.`;

const suggestionSchema = z.object({ folder: z.string().nullable() });

/** The folder suggested for each meeting, until it is moved or dismissed. */
export const useFolderSuggestions = create<{
  suggestions: Record<string, string>;
  suggest: (sessionId: string, folder: string) => void;
  clear: (sessionId: string) => void;
}>((set) => ({
  suggestions: {},
  suggest: (sessionId, folder) =>
    set((state) => ({
      suggestions: { ...state.suggestions, [sessionId]: folder },
    })),
  clear: (sessionId) =>
    set((state) => {
      const { [sessionId]: _, ...rest } = state.suggestions;
      return { suggestions: rest };
    }),
}));

/**
 * The model's pick among `folders` for a meeting, or null when it picked
 * none or answered with a folder that isn't one of them.
 */
export async function pickFolder({
  model,
  title,
  summary,
  folders,
  signal,
}: {
  model: LanguageModel;
  title: string;
  summary: string;
  folders: string[];
  signal?: AbortSignal;
}): Promise<string | null> {
  if (folders.length === 0) return null;
  const result = await generateText({
    model,
    system: SYSTEM_PROMPT,
    prompt: JSON.stringify({
      folders: folders.slice(0, MAX_FOLDERS),
      title,
      summary: summary.slice(0, MAX_SUMMARY_CHARS),
    }),
    output: Output.object({ schema: suggestionSchema }),
    maxRetries: 1,
    maxOutputTokens: 256,
    timeout: { totalMs: GENERATION_TIMEOUT_MS },
    abortSignal: signal,
  });
  return matchFolder(result.output.folder, folders);
}

/** `answer` as one of `folders`, ignoring case and stray slashes. */
export function matchFolder(
  answer: string | null,
  folders: string[],
): string | null {
  const wanted = normalizeFolderPath(answer ?? "")?.toLocaleLowerCase();
  if (!wanted) return null;
  return (
    folders.find((folder) => folder.toLocaleLowerCase() === wanted) ?? null
  );
}

/**
 * After a summary, suggests a folder for a meeting that is in none, when the
 * person keeps folders and has the suggestion on. Failures only skip it.
 */
export async function suggestMeetingFolder({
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
  if (!resolveConfigValue("summary_suggest_folder", settings)) return;
  const [session] = await liveQueryClient.execute<{
    title: string;
    folder_path: string;
  }>(
    `SELECT title, folder_path FROM sessions WHERE id = ? AND deleted_at IS NULL`,
    [sessionId],
  );
  if (!session) return;
  const current = normalizeFolderPath(session.folder_path);
  // A note never changes hands because of a suggestion.
  const teams = await loadTeams();
  const home = teamOfFolder(teams, current);
  // At the top of a company's folder is as unfiled as in no folder.
  if (current && current !== home?.rootFolder) return;
  const folders = (await loadFolderPaths()).filter(
    (path) => path !== home?.rootFolder && teamOfFolder(teams, path) === home,
  );
  const folder = await pickFolder({
    model,
    title: session.title,
    summary,
    folders,
    signal,
  });
  if (folder && !signal?.aborted) {
    useFolderSuggestions.getState().suggest(sessionId, folder);
  }
}
