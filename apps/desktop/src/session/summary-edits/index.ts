import { json2md, md2json, parseJsonContent } from "@anlg/editor/markdown";
import type { JSONContent } from "@anlg/editor/note";

import { keepUnchangedBlocks, undoChange } from "./merge";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import {
  flushCanonicalSessionEditorChanges,
  isSummaryEditorFocused,
} from "~/session/editor-activity";
import { dropPendingAutoEnhance } from "~/session/queries/enhanced-notes";
import { ensureFirstLineTitle } from "~/session/title-content";
import { id } from "~/shared/utils";

const KEPT_PER_SUMMARY = 20;

export type SummaryEditStatus = "applied" | "kept" | "undone";

type SummaryRow = {
  body: string;
  body_format: string;
  generation: string;
  updated_at: string;
  title: string;
};

type EditRow = {
  id: string;
  session_id: string;
  document_id: string;
  before_body: string;
  after_body: string;
  status: SummaryEditStatus;
};

export type ApplySummaryEditResult =
  | { type: "applied"; editId: string }
  | { type: "unchanged" }
  // Someone changed the summary after the chat read it, so they should see
  // what would be replaced first.
  | { type: "needs_review" };

/** Writes the chat's replacement of a summary, which can then be undone. */
export async function applySummaryEdit({
  sessionId,
  enhancedNoteId,
  markdown,
  turnStartedAt,
}: {
  sessionId: string;
  enhancedNoteId: string;
  markdown: string;
  turnStartedAt: number | undefined;
}): Promise<ApplySummaryEditResult> {
  if (isSummaryEditorFocused(sessionId)) return { type: "needs_review" };
  const stored = await loadSummary(enhancedNoteId);
  await flushCanonicalSessionEditorChanges(sessionId);

  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    const summary = await loadSummary(enhancedNoteId);
    if (!stored || !summary) throw new Error("Summary no longer exists");
    const before = summaryDocument(summary);
    const typed =
      !sameText(before, summaryDocument(stored)) ||
      (turnStartedAt !== undefined &&
        Date.parse(stored.updated_at) > turnStartedAt &&
        !(await isLastEditResult(enhancedNoteId, stored.body)));
    if (typed) return { type: "needs_review" };

    const after = keepUnchangedBlocks(
      before,
      ensureFirstLineTitle(md2json(markdown), summary.title),
    );
    if (sameText(before, after)) {
      return { type: "unchanged" };
    }

    const editId = id();
    const now = new Date().toISOString();
    const body = JSON.stringify(after);
    await executeTransaction([
      ...replaceSummary({
        sessionId,
        enhancedNoteId,
        from: summary.body,
        to: body,
        now,
      }),
      {
        sql: `
          INSERT INTO summary_edits (
            id, session_id, document_id, before_body, after_body, generation,
            status, created_at, updated_at
          ) VALUES (?, ?, ?, ?, ?, ?, 'applied', ?, ?)
        `,
        params: [
          editId,
          sessionId,
          enhancedNoteId,
          JSON.stringify(before),
          body,
          summary.generation,
          now,
          now,
        ],
      },
      {
        sql: `
          DELETE FROM summary_edits
          WHERE document_id = ?
            AND id NOT IN (
              SELECT id FROM summary_edits
              WHERE document_id = ?
              ORDER BY created_at DESC, id DESC
              LIMIT ${KEPT_PER_SUMMARY}
            )
        `,
        params: [enhancedNoteId, enhancedNoteId],
      },
    ]);
    return { type: "applied", editId };
  });
}

export type UndoSummaryEditResult =
  | "undone"
  // Undone, except where someone had written over the change.
  | "undone_except_edits"
  | "nothing_to_undo";

/** Takes the chat's change back out, never what someone wrote since. */
export async function undoSummaryEdit(
  editId: string,
): Promise<UndoSummaryEditResult> {
  const sessionId = (await loadEdit(editId))?.session_id;
  if (!sessionId) return "nothing_to_undo";
  await flushCanonicalSessionEditorChanges(sessionId);

  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    const edit = await loadEdit(editId);
    const summary = edit && (await loadSummary(edit.document_id));
    if (!edit || !summary || edit.status === "undone") return "nothing_to_undo";

    const { document, keptEdits, changed } = undoChange({
      before: parseJsonContent(edit.before_body),
      after: parseJsonContent(edit.after_body),
      current: summaryDocument(summary),
    });
    if (!changed) return "nothing_to_undo";

    const now = new Date().toISOString();
    await executeTransaction([
      ...replaceSummary({
        sessionId,
        enhancedNoteId: edit.document_id,
        from: summary.body,
        to: JSON.stringify(document),
        now,
      }),
      setStatus(editId, "undone", now),
    ]);
    return keptEdits ? "undone_except_edits" : "undone";
  });
}

/** Stops showing a change in the note. The chat can still undo it. */
export async function keepSummaryEdit(editId: string): Promise<void> {
  await executeTransaction([
    setStatus(editId, "kept", new Date().toISOString()),
  ]);
}

/** The chat's latest change to a summary, while the note still shows it. */
export function useShownSummaryEdit(enhancedNoteId: string) {
  const { data = null } = useLiveQuery<
    Pick<EditRow, "id" | "before_body" | "after_body">,
    { id: string; before: JSONContent; after: JSONContent } | null
  >({
    sql: `
      SELECT edit.id, edit.before_body, edit.after_body
      FROM summary_edits AS edit
      JOIN session_documents AS document ON document.id = edit.document_id
      WHERE edit.document_id = ?
        AND edit.generation = document.generation_metadata_json
        AND edit.status = 'applied'
        AND NOT EXISTS (
          SELECT 1 FROM summary_edits AS later
          WHERE later.document_id = edit.document_id
            AND later.created_at > edit.created_at
            AND later.status <> 'undone'
        )
      ORDER BY edit.created_at DESC
      LIMIT 1
    `,
    params: [enhancedNoteId],
    enabled: Boolean(enhancedNoteId),
    mapRows: ([row]) =>
      row
        ? {
            id: row.id,
            before: parseJsonContent(row.before_body),
            after: parseJsonContent(row.after_body),
          }
        : null,
  });
  return data;
}

export function useSummaryEditStatus(editId: string): SummaryEditStatus | null {
  const { data = null } = useLiveQuery<
    Pick<EditRow, "status">,
    SummaryEditStatus | null
  >({
    sql: "SELECT status FROM summary_edits WHERE id = ?",
    params: [editId],
    enabled: Boolean(editId),
    mapRows: ([row]) => row?.status ?? null,
  });
  return data;
}

async function loadSummary(enhancedNoteId: string) {
  const [row] = await liveQueryClient.execute<SummaryRow>(
    `
      SELECT
        document.body,
        document.body_format,
        document.generation_metadata_json AS generation,
        document.updated_at,
        session.title
      FROM session_documents AS document
      JOIN sessions AS session ON session.id = document.session_id
      WHERE document.id = ?
        AND document.kind IN ('summary', 'template_output')
        AND document.deleted_at IS NULL
    `,
    [enhancedNoteId],
  );
  return row ?? null;
}

async function loadEdit(editId: string) {
  const [row] = await liveQueryClient.execute<EditRow>(
    `
      SELECT id, session_id, document_id, before_body, after_body, status
      FROM summary_edits
      WHERE id = ?
    `,
    [editId],
  );
  return row ?? null;
}

// A second change in one answer follows the chat's own first one.
async function isLastEditResult(enhancedNoteId: string, body: string) {
  const [row] = await liveQueryClient.execute<{ after_body: string }>(
    `
      SELECT after_body FROM summary_edits
      WHERE document_id = ? AND status <> 'undone'
      ORDER BY created_at DESC
      LIMIT 1
    `,
    [enhancedNoteId],
  );
  return (
    row !== undefined &&
    sameText(parseJsonContent(row.after_body), parseJsonContent(body))
  );
}

// With the title the editor adds when it opens a summary without one.
function summaryDocument(row: SummaryRow): JSONContent {
  return ensureFirstLineTitle(
    row.body_format === "markdown"
      ? md2json(row.body)
      : parseJsonContent(row.body),
    row.title,
  );
}

function sameText(left: JSONContent, right: JSONContent): boolean {
  return json2md(left).trim() === json2md(right).trim();
}

function replaceSummary({
  sessionId,
  enhancedNoteId,
  from,
  to,
  now,
}: {
  sessionId: string;
  enhancedNoteId: string;
  from: string;
  to: string;
  now: string;
}) {
  return [
    {
      // Another window may have saved the summary since it was read.
      sql: `
        UPDATE session_documents
        SET body = ?, body_format = 'prosemirror_json', updated_at = ?
        WHERE id = ? AND body = ? AND deleted_at IS NULL
      `,
      params: [to, now, enhancedNoteId, from],
      expectedRowsAffected: 1,
    },
    dropPendingAutoEnhance(enhancedNoteId, sessionId, to),
  ];
}

function setStatus(editId: string, status: SummaryEditStatus, now: string) {
  return {
    sql: "UPDATE summary_edits SET status = ?, updated_at = ? WHERE id = ?",
    params: [status, now, editId],
  };
}
