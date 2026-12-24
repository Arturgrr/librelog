import type { ToolSet } from "ai";
import { create } from "zustand";

import { liveQueryClient } from "~/db";

/**
 * The meetings a chat question may read: the chosen meetings, folders and tags
 * (any of them), within the time range when there is one. Sensitive and
 * deleted meetings never count, even when chosen.
 */
export type QuestionScope = {
  meetings: Array<{ id: string; title: string }>;
  folders: string[];
  tags: string[];
  /** ISO timestamps; `to` is exclusive. */
  range: { from: string; to: string } | null;
};

export const EMPTY_SCOPE: QuestionScope = {
  meetings: [],
  folders: [],
  tags: [],
  range: null,
};

export function isScopeEmpty(scope: QuestionScope | undefined | null) {
  return (
    !scope ||
    (scope.meetings.length === 0 &&
      scope.folders.length === 0 &&
      scope.tags.length === 0 &&
      scope.range === null)
  );
}

/** The last `days` days, through the end of today. */
export function rangeOfLastDays(days: number, now = new Date()) {
  const to = new Date(now);
  to.setHours(24, 0, 0, 0);
  const from = new Date(to);
  from.setDate(from.getDate() - days);
  return { from: from.toISOString(), to: to.toISOString() };
}

export const useQuestionScope = create<{ scope: QuestionScope }>(() => ({
  scope: EMPTY_SCOPE,
}));

export function updateQuestionScope(
  update: (scope: QuestionScope) => QuestionScope,
) {
  useQuestionScope.setState(({ scope }) => ({ scope: update(scope) }));
}

const SCOPE_MEETINGS_SQL = `
  SELECT id FROM sessions
  WHERE deleted_at IS NULL AND sensitive = 0
    AND (
      (? = 0 AND ? = 0 AND ? = 0)
      OR id IN (SELECT value FROM json_each(?))
      OR EXISTS (
        SELECT 1 FROM json_each(?) AS folder
        WHERE sessions.folder_path = folder.value
          OR sessions.folder_path LIKE folder.value || '/%'
      )
      OR EXISTS (
        SELECT 1 FROM session_tags AS link
        JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
        JOIN json_each(?) AS wanted
          ON tag.name = wanted.value
          OR substr(tag.name, 1, length(wanted.value) + 1) = wanted.value || '/'
        WHERE link.session_id = sessions.id AND link.deleted_at IS NULL
      )
    )
    AND (? IS NULL OR COALESCE(NULLIF(started_at, ''), created_at) >= ?)
    AND (? IS NULL OR COALESCE(NULLIF(started_at, ''), created_at) < ?)
`;

export async function loadScopeMeetingIds(
  scope: QuestionScope,
): Promise<Set<string>> {
  const from = scope.range?.from ?? null;
  const to = scope.range?.to ?? null;
  const rows = await liveQueryClient.execute<{ id: string }>(
    SCOPE_MEETINGS_SQL,
    [
      scope.meetings.length,
      scope.folders.length,
      scope.tags.length,
      JSON.stringify(scope.meetings.map((meeting) => meeting.id)),
      JSON.stringify(scope.folders),
      JSON.stringify(scope.tags),
      from,
      from,
      to,
      to,
    ],
  );
  return new Set(rows.map((row) => row.id));
}

/** Tools that only read meetings, plus drafts, which read nothing. */
const SCOPED_TOOLS = new Set([
  "list_meetings",
  "get_meeting",
  "get_meeting_transcript",
  "get_recurring_meeting_history",
  "review_meetings",
  "search_meeting_content",
  "find_related_meetings",
  "search_meetings",
  "semantic_search",
  "draft_email",
  "draft_calendar_event",
]);

/** Searches that rank before the scope filters, so they fetch more. */
const WIDENED_SEARCHES: Record<string, number> = {
  search_meetings: 5,
  semantic_search: 5,
};
const WIDENED_LIMIT = 50;

type Execute = (input: unknown, options: unknown) => Promise<unknown>;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function inScope(item: unknown, allowed: Set<string>) {
  if (!isRecord(item)) return true;
  const id = item.meeting_id ?? item.id;
  return typeof id !== "string" || allowed.has(id);
}

function filterOutput(output: unknown, allowed: Set<string>, limit?: number) {
  if (!isRecord(output)) return output;
  const next = { ...output };
  if (Array.isArray(next.meetings)) {
    next.meetings = next.meetings.filter((item) => inScope(item, allowed));
  }
  if (Array.isArray(next.results)) {
    const kept = next.results.filter((item) => inScope(item, allowed));
    next.results = limit === undefined ? kept : kept.slice(0, limit);
  }
  return next;
}

/**
 * Narrows the chat's tools to the meetings in `allowed`: tools that change
 * data or read other things are left out, a meeting outside the scope is
 * refused, and lists and search results keep only meetings inside it.
 */
export function restrictToolsToScope(
  tools: ToolSet,
  allowed: Set<string>,
): ToolSet {
  const scoped: ToolSet = {};
  for (const [name, tool] of Object.entries(tools)) {
    if (!SCOPED_TOOLS.has(name)) continue;
    const execute = (tool as { execute?: Execute }).execute;
    if (typeof execute !== "function") {
      scoped[name] = tool;
      continue;
    }
    scoped[name] = {
      ...tool,
      execute: async (input: unknown, options: unknown) => {
        const params = isRecord(input) ? { ...input } : {};
        if (
          typeof params.meeting_id === "string" &&
          !allowed.has(params.meeting_id)
        ) {
          throw new Error(
            "That meeting is outside the meetings chosen for this question.",
          );
        }
        if (name === "search_meeting_content" || name === "review_meetings") {
          const requested = Array.isArray(params.meeting_ids)
            ? params.meeting_ids.filter(
                (id): id is string => typeof id === "string",
              )
            : [];
          params.meeting_ids =
            requested.length > 0
              ? requested.filter((id) => allowed.has(id))
              : [...allowed];
          if (
            name === "search_meeting_content" &&
            (params.meeting_ids as string[]).length === 0
          ) {
            return { query: params.query, results: [] };
          }
        }
        const defaultLimit = WIDENED_SEARCHES[name];
        if (defaultLimit !== undefined) {
          const limit =
            typeof params.limit === "number" ? params.limit : defaultLimit;
          const output = await execute(
            { ...params, limit: WIDENED_LIMIT },
            options,
          );
          return filterOutput(output, allowed, limit);
        }
        return filterOutput(await execute(params, options), allowed);
      },
    } as ToolSet[string];
  }
  return scoped;
}

/** What the model is told about the scope, beside the question. */
export function describeScope(scope: QuestionScope, count: number) {
  const parts: string[] = [];
  if (scope.meetings.length > 0) {
    parts.push(
      `meetings: ${scope.meetings
        .map((meeting) => `${meeting.title || "Untitled"} (${meeting.id})`)
        .join(", ")}`,
    );
  }
  if (scope.folders.length > 0) {
    parts.push(`folders: ${scope.folders.join(", ")}`);
  }
  if (scope.range) {
    parts.push(`from ${scope.range.from} until ${scope.range.to}`);
  }
  return [
    `<question_scope>`,
    `The user limited this question to ${parts.join("; ")}.`,
    `${count} meetings match. Answer only from them; the tools only return these meetings.`,
    `</question_scope>`,
  ].join("\n");
}
