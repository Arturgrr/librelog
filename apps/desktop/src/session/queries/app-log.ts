import { useLiveQuery } from "~/db";

export type SessionAppLogRow = {
  app_name: string;
  app_id: string;
  window_title: string;
  started_at: string;
  ended_at: string;
};

const EMPTY: SessionAppLogRow[] = [];

/** The apps that were in front while this meeting recorded, in order. */
export function useSessionAppLog(sessionId: string): SessionAppLogRow[] {
  const { data = EMPTY } = useLiveQuery<SessionAppLogRow, SessionAppLogRow[]>({
    sql: `
        SELECT app_name, app_id, window_title, started_at, ended_at
        FROM session_app_log
        WHERE session_id = ?
        ORDER BY started_at
      `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows,
  });
  return sessionId ? data : EMPTY;
}

/**
 * Time spent in each app, longest first, adding up its stretches.
 */
export function summarizeAppLog(
  rows: readonly SessionAppLogRow[],
): { app_name: string; ms: number }[] {
  const totals = new Map<string, number>();
  for (const row of rows) {
    const ms = Date.parse(row.ended_at) - Date.parse(row.started_at);
    if (!Number.isFinite(ms) || ms <= 0) continue;
    totals.set(row.app_name, (totals.get(row.app_name) ?? 0) + ms);
  }
  return [...totals.entries()]
    .map(([app_name, ms]) => ({ app_name, ms }))
    .sort((a, b) => b.ms - a.ms);
}
