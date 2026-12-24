import { generateText, type LanguageModel, Output } from "ai";
import { z } from "zod";
import { create } from "zustand";

import { liveQueryClient } from "~/db";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";
import { hasTag, normalizeTagName } from "~/tags/names";
import { addSessionTags, loadTagTree } from "~/tags/queries";

const MAX_TAGS = 300;
const MAX_SUGGESTIONS = 4;
const MAX_SUMMARY_CHARS = 6_000;
const GENERATION_TIMEOUT_MS = 30_000;

const suggestionSchema = z.object({ tags: z.array(z.string()) });

/** The tags suggested for each note, until they are added or dismissed. */
export const useTagSuggestions = create<{
  suggestions: Record<string, string[]>;
  suggest: (sessionId: string, tags: string[]) => void;
}>((set) => ({
  suggestions: {},
  suggest: (sessionId, tags) =>
    set((state) => ({
      suggestions: { ...state.suggestions, [sessionId]: tags },
    })),
}));

/** The model's tags that may be offered: valid, and new to the note. */
export function matchTags(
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
  const tags = answer
    .map(normalizeTagName)
    .filter((tag): tag is string => tag !== null)
    .filter((tag) => allowNew || existing.includes(tag))
    .filter((tag) => !hasTag(current, tag));
  return [...new Set(tags)].slice(0, MAX_SUGGESTIONS);
}

/**
 * After a summary, suggests tags for the note, or adds them when the person
 * chose that. Failures only skip it.
 */
export async function suggestMeetingTags({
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
  const existing = (await loadTagTree()).map(({ path }) => path);
  if (existing.length === 0 && !allowNew) return;
  const [session] = await liveQueryClient.execute<{
    title: string;
    tags: string;
  }>(
    `SELECT title, COALESCE((
       SELECT group_concat(tag.name, char(10))
       FROM session_tags AS link
       JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
       WHERE link.session_id = sessions.id AND link.deleted_at IS NULL
     ), '') AS tags
     FROM sessions WHERE id = ? AND deleted_at IS NULL`,
    [sessionId],
  );
  if (!session) return;
  const current = session.tags.split("\n").filter(Boolean);

  const result = await generateText({
    model,
    system: `You tag a meeting note so the person can find it later.

- Return at most ${MAX_SUGGESTIONS} tags that clearly fit the title and summary, or none.
- Prefer the most specific of the existing tags, written exactly as listed. A "/" separates a tag from its subtag.
${
  allowNew
    ? `- When no existing tag fits, you may make a short lower-case one, in the note's language, as a subtag of an existing tag when it belongs there.`
    : "- Never invent a tag."
}
- Skip the tags the note already has.`,
    prompt: JSON.stringify({
      existing: existing.slice(0, MAX_TAGS),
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
  const tags = matchTags(result.output.tags, { existing, current, allowNew });
  if (tags.length === 0 || signal?.aborted) return;
  if (resolveConfigValue("summary_accept_tags", settings)) {
    await addSessionTags(sessionId, tags);
  } else {
    useTagSuggestions.getState().suggest(sessionId, tags);
  }
}
