import { useLiveQuery } from "~/db";
import {
  type SummaryFreshness,
  summaryDocument,
  summaryFreshness,
  TRANSCRIPT_SIGNATURE_SQL,
} from "~/services/enhancer/generation-record";

type SummaryFreshnessRow = {
  body: string;
  body_format: string;
  generation_metadata_json: string;
  session_title: string;
  transcript_signature: string;
};

const NOT_STALE: SummaryFreshness = {
  edited: false,
  transcriptChanged: false,
  fallbackModel: null,
};

/** Whether a summary was edited, or its transcript changed, since it was generated. */
export function useSummaryFreshness(sessionId: string, enhancedNoteId: string) {
  const { data = NOT_STALE } = useLiveQuery<
    SummaryFreshnessRow,
    SummaryFreshness
  >({
    sql: `
      SELECT
        document.body,
        document.body_format,
        document.generation_metadata_json,
        session.title AS session_title,
        (${TRANSCRIPT_SIGNATURE_SQL}) AS transcript_signature
      FROM session_documents AS document
      JOIN sessions AS session ON session.id = document.session_id
      WHERE document.id = ? AND document.deleted_at IS NULL
    `,
    params: [sessionId, enhancedNoteId],
    enabled: Boolean(sessionId && enhancedNoteId),
    mapRows: (rows) => {
      const row = rows[0];
      if (!row) return NOT_STALE;
      return summaryFreshness({
        metadataJson: row.generation_metadata_json,
        document: summaryDocument(row.body, row.body_format),
        sessionTitle: row.session_title,
        transcriptSignature: row.transcript_signature,
      });
    },
  });
  return data;
}
