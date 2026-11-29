import type { Chapter } from "./rules";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

export type StoredChapters = { refined: boolean; chapters: Chapter[] };

const EMPTY: StoredChapters = { refined: false, chapters: [] };

const CHAPTERS_SQL = `SELECT chapters_json FROM sessions WHERE id = ? AND deleted_at IS NULL LIMIT 1`;

/** Reads the `sessions.chapters_json` document; anything unreadable is none. */
function parseStoredChapters(json: string | null | undefined) {
  if (!json) return EMPTY;
  try {
    const value = JSON.parse(json) as {
      refined?: unknown;
      chapters?: unknown;
    };
    const chapters = Array.isArray(value.chapters)
      ? value.chapters.flatMap((raw): Chapter[] => {
          const title = typeof raw?.title === "string" ? raw.title.trim() : "";
          const startMs = Number(raw?.start_ms);
          if (!title || !Number.isFinite(startMs)) return [];
          return [
            {
              title,
              summary:
                typeof raw.summary === "string" ? raw.summary.trim() : "",
              startMs: Math.max(0, Math.round(startMs)),
            },
          ];
        })
      : [];
    chapters.sort((left, right) => left.startMs - right.startMs);
    return { refined: value.refined === true, chapters };
  } catch {
    return EMPTY;
  }
}

function serializeStoredChapters(stored: StoredChapters) {
  return JSON.stringify({
    refined: stored.refined,
    chapters: stored.chapters.map((chapter) => ({
      title: chapter.title,
      summary: chapter.summary,
      start_ms: chapter.startMs,
    })),
  });
}

export function useSessionChapters(sessionId: string): StoredChapters {
  const { data = EMPTY } = useLiveQuery<
    { chapters_json: string },
    StoredChapters
  >({
    sql: CHAPTERS_SQL,
    params: [sessionId],
    enabled: sessionId.length > 0,
    mapRows: (rows) => parseStoredChapters(rows[0]?.chapters_json),
  });
  return data;
}

export async function loadSessionChapters(
  sessionId: string,
): Promise<StoredChapters> {
  const rows = await liveQueryClient.execute<{ chapters_json: string }>(
    CHAPTERS_SQL,
    [sessionId],
  );
  return parseStoredChapters(rows[0]?.chapters_json);
}

export function saveSessionChapters(
  sessionId: string,
  stored: StoredChapters,
): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    await executeTransaction([
      {
        sql: `UPDATE sessions SET chapters_json = ? WHERE id = ? AND deleted_at IS NULL`,
        params: [serializeStoredChapters(stored), sessionId],
      },
    ]);
  });
}
