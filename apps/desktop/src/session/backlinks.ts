import { useLiveQuery } from "~/db";

export type Backlink = { id: string; title: string; created_at: string };

const EMPTY: Backlink[] = [];

/**
 * Notes whose memo or summary mention the given note, whether by `@` or by
 * `[[`. Both write the same mention node, which stores the note's id in its
 * attributes, so matching the serialized attribute finds every mention
 * without parsing each document.
 */
export const BACKLINKS_SQL = `
  SELECT DISTINCT source.id, source.title, source.created_at
  FROM session_documents AS document
  JOIN sessions AS source ON source.id = document.session_id
  WHERE document.deleted_at IS NULL
    AND source.deleted_at IS NULL
    AND source.id != ?1
    AND document.kind IN ('note', 'summary', 'template_output')
    AND instr(document.body, '"mention-@"') > 0
    AND instr(document.body, '"id":' || json_quote(?1)) > 0
  ORDER BY source.created_at DESC, source.id
`;

export function useBacklinks(sessionId: string): Backlink[] {
  const { data = EMPTY } = useLiveQuery<Backlink, Backlink[]>({
    sql: BACKLINKS_SQL,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows,
  });
  return sessionId ? data : EMPTY;
}
