import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

// Kept in the session's metadata, so older builds ignore it.
const SUMMARY_LANGUAGE_SQL = `
  SELECT CASE
    WHEN json_valid(metadata_json)
      AND json_type(metadata_json, '$.summaryLanguage') = 'text'
    THEN json_extract(metadata_json, '$.summaryLanguage')
    ELSE ''
  END AS language
  FROM sessions
  WHERE id = ? AND deleted_at IS NULL
  LIMIT 1
`;

/** The language chosen for this meeting's summaries; "" follows the settings. */
export function useSessionSummaryLanguage(sessionId: string): string {
  const { data = "" } = useLiveQuery<{ language: string }, string>({
    sql: SUMMARY_LANGUAGE_SQL,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows[0]?.language ?? "",
  });
  return data;
}

export async function loadSessionSummaryLanguage(
  sessionId: string,
): Promise<string> {
  const rows = await liveQueryClient.execute<{ language: string }>(
    SUMMARY_LANGUAGE_SQL,
    [sessionId],
  );
  return rows[0]?.language ?? "";
}

export function setSessionSummaryLanguage(sessionId: string, language: string) {
  return enqueueDatabaseWrite(`session:${sessionId}`, () =>
    executeTransaction([
      {
        sql: language
          ? `
            UPDATE sessions
            SET metadata_json = json_set(
              CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
              '$.summaryLanguage', ?
            )
            WHERE id = ? AND deleted_at IS NULL
          `
          : `
            UPDATE sessions
            SET metadata_json = json_remove(metadata_json, '$.summaryLanguage')
            WHERE id = ? AND deleted_at IS NULL AND json_valid(metadata_json)
          `,
        params: language ? [language, sessionId] : [sessionId],
      },
    ]),
  );
}
