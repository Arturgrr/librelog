import {
  type JSONContent,
  md2json,
  parseJsonContent,
} from "@anlg/editor/markdown";

import { executeTransaction, liveQueryClient } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

// `content_version` changes whenever a transcript's words do (retranscribed,
// edited or replaced), so this names the transcript a summary was made from.
export const TRANSCRIPT_SIGNATURE_SQL = `
  SELECT COALESCE(group_concat(signature, ','), '') AS signature
  FROM (
    SELECT id || ':' || content_version AS signature
    FROM transcripts
    WHERE session_id = ? AND deleted_at IS NULL
    ORDER BY id
  )
`;

type GenerationRecord = {
  summaryTextHash?: unknown;
  transcriptSignature?: unknown;
  fallbackModel?: unknown;
};

export async function loadTranscriptSignature(
  sessionId: string,
): Promise<string> {
  const rows = await liveQueryClient.execute<{ signature: string }>(
    TRANSCRIPT_SIGNATURE_SQL,
    [sessionId],
  );
  return rows[0]?.signature ?? "";
}

export function summaryDocument(body: string, bodyFormat: string) {
  return bodyFormat === "markdown" ? md2json(body) : parseJsonContent(body);
}

/**
 * A hash of the summary's words. The leading title heading is left out, as
 * renaming the note rewrites it, and so are formatting and spacing, which
 * the editor may normalize without anyone editing the text.
 */
export function summaryTextHash(
  document: JSONContent,
  sessionTitle: string,
): string {
  const [first, ...rest] = document.content ?? [];
  const firstIsTitle =
    first?.type === "heading" &&
    first.attrs?.level === 1 &&
    [sessionTitle.trim(), ""].includes(nodeText(first).trim());
  const text = (firstIsTitle ? rest : (document.content ?? []))
    .map(nodeText)
    .join("\n")
    .replace(/\s+/g, " ")
    .trim();
  return fnv1a(text);
}

function nodeText(node: JSONContent): string {
  if (node.type === "text") return node.text ?? "";
  return (node.content ?? []).map(nodeText).join(" ");
}

function fnv1a(text: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index++) {
    hash ^= text.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193);
  }
  return `${text.length}:${(hash >>> 0).toString(16)}`;
}

export type SummaryFreshness = {
  edited: boolean;
  transcriptChanged: boolean;
  /** The model that wrote it because the chosen one failed. */
  fallbackModel: string | null;
};

/**
 * Whether a summary was edited since it was generated, and whether its
 * transcript changed since. Both are false for summaries generated before
 * this was recorded.
 */
export function summaryFreshness({
  metadataJson,
  document,
  sessionTitle,
  transcriptSignature,
}: {
  metadataJson: string;
  document: JSONContent;
  sessionTitle: string;
  transcriptSignature: string;
}): SummaryFreshness {
  let record: GenerationRecord = {};
  try {
    const parsed = JSON.parse(metadataJson) as unknown;
    if (parsed && typeof parsed === "object") record = parsed;
  } catch {
    // Older or foreign metadata says nothing about the generation.
  }
  return {
    edited:
      typeof record.summaryTextHash === "string" &&
      record.summaryTextHash !== summaryTextHash(document, sessionTitle),
    transcriptChanged:
      typeof record.transcriptSignature === "string" &&
      record.transcriptSignature !== transcriptSignature,
    fallbackModel:
      typeof record.fallbackModel === "string" && record.fallbackModel
        ? record.fallbackModel
        : null,
  };
}

/** Keeps a summary as it is for the current transcript. */
export function acknowledgeTranscriptChange(
  sessionId: string,
  noteId: string,
): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    await executeTransaction([
      {
        sql: `
          UPDATE session_documents
          SET generation_metadata_json = json_set(
            generation_metadata_json,
            '$.transcriptSignature',
            (${TRANSCRIPT_SIGNATURE_SQL})
          )
          WHERE id = ?
            AND json_valid(generation_metadata_json)
            AND json_type(generation_metadata_json, '$.transcriptSignature') = 'text'
        `,
        params: [sessionId, noteId],
      },
    ]);
  });
}

/** Stops telling that the fallback model wrote a summary. */
export function dismissFallbackModel(
  sessionId: string,
  noteId: string,
): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    await executeTransaction([
      {
        sql: `
          UPDATE session_documents
          SET generation_metadata_json =
            json_remove(generation_metadata_json, '$.fallbackModel')
          WHERE id = ? AND json_valid(generation_metadata_json)
        `,
        params: [noteId],
      },
    ]);
  });
}

/** Remembers what a just-saved summary says and which transcript it read. */
export function recordSummaryGeneration({
  sessionId,
  noteId,
  transcriptSignature,
  fallbackModel = null,
}: {
  sessionId: string;
  noteId: string;
  transcriptSignature: string;
  fallbackModel?: { provider: string; model: string } | null;
}): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    const [row] = await liveQueryClient.execute<{
      body: string;
      body_format: string;
      title: string;
    }>(
      `
        SELECT document.body, document.body_format, session.title
        FROM session_documents AS document
        JOIN sessions AS session ON session.id = document.session_id
        WHERE document.id = ? AND document.deleted_at IS NULL
      `,
      [noteId],
    );
    if (!row) return;
    const hash = summaryTextHash(
      summaryDocument(row.body, row.body_format),
      row.title,
    );
    await executeTransaction([
      {
        sql: `
          UPDATE session_documents
          SET generation_metadata_json = json_set(
            CASE WHEN json_valid(generation_metadata_json)
              THEN generation_metadata_json ELSE '{}' END,
            '$.summaryTextHash', ?,
            '$.transcriptSignature', ?,
            '$.fallbackModel', ?
          )
          WHERE id = ? AND deleted_at IS NULL
        `,
        params: [
          hash,
          transcriptSignature,
          fallbackModel?.model ?? null,
          noteId,
        ],
      },
    ]);
  });
}
