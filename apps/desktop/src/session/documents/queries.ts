import {
  type GeneratedDocumentKind,
  type GeneratedDocuments,
  parseGeneratedDocuments,
  withDocumentVersion,
} from "./model";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

// Kept in the session's metadata, so no schema change is needed and the
// documents go wherever the session goes.
const DOCUMENTS_SQL = `
  SELECT CASE WHEN json_valid(metadata_json)
    THEN json_extract(metadata_json, '$.generatedDocuments')
  END AS documents
  FROM sessions
  WHERE id = ? AND deleted_at IS NULL
  LIMIT 1
`;

const EMPTY: GeneratedDocuments = {};

export function useGeneratedDocuments(sessionId: string): GeneratedDocuments {
  const { data = EMPTY } = useLiveQuery<
    { documents: string | null },
    GeneratedDocuments
  >({
    sql: DOCUMENTS_SQL,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => parseGeneratedDocuments(rows[0]?.documents ?? null),
  });
  return data;
}

/** Adds `text` as the newest version of the session's `kind` document. */
export function saveGeneratedDocument(
  sessionId: string,
  kind: GeneratedDocumentKind,
  text: string,
) {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    const rows = await liveQueryClient.execute<{ documents: string | null }>(
      DOCUMENTS_SQL,
      [sessionId],
    );
    const next = withDocumentVersion(
      parseGeneratedDocuments(rows[0]?.documents ?? null),
      kind,
      { id: crypto.randomUUID(), at: new Date().toISOString(), text },
    );
    await executeTransaction([
      {
        sql: `
          UPDATE sessions
          SET metadata_json = json_set(
            CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
            '$.generatedDocuments', json(?)
          )
          WHERE id = ? AND deleted_at IS NULL
        `,
        params: [JSON.stringify(next), sessionId],
      },
    ]);
  });
}
