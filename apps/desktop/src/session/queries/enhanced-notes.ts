import { t } from "@lingui/core/macro";
import { useCallback } from "react";

import { md2json } from "@anlg/editor/markdown";
import {
  hasSummaryContent,
  visibleSummaryDocuments,
} from "@anlg/utils/session";

import type { EnhancedNoteRecord } from "./types";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

type EnhancedNoteSqlRow = {
  id: string;
  session_id: string;
  title: string;
  body: string;
  body_format: string;
  template_id: string;
  sort_order: number;
  kind: string;
  created_at: string;
  updated_at: string;
  generation_metadata_json: string;
};

const PENDING_AUTO_ENHANCE_SETTING_PREFIX = "auto_enhance_pending:";
const EMPTY_ENHANCED_NOTES: EnhancedNoteRecord[] = [];

export function useEnhancedNoteRecords(
  sessionId: string,
): EnhancedNoteRecord[] {
  const { data = EMPTY_ENHANCED_NOTES } = useLiveQuery<
    EnhancedNoteSqlRow,
    EnhancedNoteRecord[]
  >({
    sql: `
      SELECT
        id,
        session_id,
        title,
        body,
        body_format,
        template_id,
        sort_order,
        kind,
        created_at,
        updated_at,
        generation_metadata_json
      FROM session_documents
      WHERE session_id = ?
        AND kind IN ('summary', 'template_output')
        AND deleted_at IS NULL
      ORDER BY sort_order, id
    `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => visibleSummaryDocuments(rows).map(mapEnhancedNoteRow),
  });
  return sessionId ? data : EMPTY_ENHANCED_NOTES;
}

export function useEnhancedNote(
  enhancedNoteId: string,
): EnhancedNoteRecord | null {
  const { data = null } = useLiveQuery<
    EnhancedNoteSqlRow,
    EnhancedNoteRecord | null
  >({
    sql: `
      SELECT
        id,
        session_id,
        title,
        body,
        body_format,
        template_id,
        sort_order,
        kind,
        created_at,
        updated_at,
        generation_metadata_json
      FROM session_documents
      WHERE id = ?
        AND kind IN ('summary', 'template_output')
        AND deleted_at IS NULL
      LIMIT 1
    `,
    params: [enhancedNoteId],
    enabled: Boolean(enhancedNoteId),
    mapRows: (rows) => {
      const row = rows[0];
      return row ? mapEnhancedNoteRow(row) : null;
    },
  });
  return enhancedNoteId ? data : null;
}

export function useUpdateEnhancedNoteContent(
  enhancedNoteId: string,
  sessionId: string,
) {
  return useCallback(
    (content: string, sessionTitle?: string) =>
      updateEnhancedNoteContent(
        enhancedNoteId,
        sessionId,
        content,
        sessionTitle,
      ),
    [enhancedNoteId, sessionId],
  );
}

/** Drops the summary waiting to be generated over a body someone now wrote. */
export function dropPendingAutoEnhance(
  enhancedNoteId: string,
  sessionId: string,
  content: string,
) {
  return {
    sql: `
      DELETE FROM app_settings
      WHERE id = ?
        AND json_valid(value_json)
        AND json_extract(
          CASE WHEN json_valid(value_json) THEN value_json ELSE '{}' END,
          '$.noteId'
        ) = ?
        AND json_extract(
          CASE WHEN json_valid(value_json) THEN value_json ELSE '{}' END,
          '$.body'
        ) <> ?
    `,
    params: [
      `${PENDING_AUTO_ENHANCE_SETTING_PREFIX}${sessionId}`,
      enhancedNoteId,
      content,
    ],
  };
}

export function updateEnhancedNoteContent(
  enhancedNoteId: string,
  sessionId: string,
  content: string,
  sessionTitle?: string,
): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    const now = new Date().toISOString();
    const statements: Array<{ sql: string; params: unknown[] }> = [
      {
        sql: `
          UPDATE session_documents
          SET body = ?, body_format = 'prosemirror_json', updated_at = ?
          WHERE id = ?
            AND kind IN ('summary', 'template_output')
            AND deleted_at IS NULL
        `,
        params: [content, now, enhancedNoteId],
      },
      dropPendingAutoEnhance(enhancedNoteId, sessionId, content),
    ];

    if (sessionTitle !== undefined) {
      statements.push({
        sql: `
          UPDATE sessions
          SET title = ?, updated_at = ?
          WHERE id = ? AND deleted_at IS NULL
        `,
        params: [sessionTitle, now, sessionId],
      });
    }

    await executeTransaction(statements);
  });
}

/** Adds the summary of a meeting that has none; it never writes over one. */
export function addFirstSummary(
  sessionId: string,
  content: string,
): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    const existing = await liveQueryClient.execute<{
      id: string;
      body: string;
      session_title: string;
    }>(
      `
        SELECT document.id, document.body, session.title AS session_title
        FROM session_documents AS document
        JOIN sessions AS session ON session.id = document.session_id
        WHERE document.session_id = ?
          AND document.kind IN ('summary', 'template_output')
          AND document.deleted_at IS NULL
        ORDER BY document.sort_order, document.id
      `,
      [sessionId],
    );
    if (
      existing.some(({ body, session_title }) =>
        hasSummaryContent(body, session_title),
      )
    ) {
      throw new Error(t`This meeting already has a summary.`);
    }

    const now = new Date().toISOString();
    // The app keeps an empty summary while it waits to write one.
    const empty = existing[0];
    if (empty) {
      await executeTransaction([
        {
          sql: `
            UPDATE session_documents
            SET body = ?, body_format = 'prosemirror_json', updated_at = ?
            WHERE id = ? AND body = ? AND deleted_at IS NULL
          `,
          params: [content, now, empty.id, empty.body],
          expectedRowsAffected: 1,
        },
        dropPendingAutoEnhance(empty.id, sessionId, content),
      ]);
      return;
    }
    await executeTransaction([
      {
        sql: `
          INSERT INTO session_documents (
            id, workspace_id, session_id, kind, template_id, title,
            body_format, body, sort_order, created_by, updated_by,
            created_at, updated_at, deleted_at
          )
          SELECT
            ?, workspace_id, id, 'summary', '', 'Summary', 'prosemirror_json',
            ?, 1, owner_user_id, owner_user_id, ?, ?, NULL
          FROM sessions
          WHERE id = ? AND deleted_at IS NULL
            AND NOT EXISTS (
              SELECT 1 FROM session_documents
              WHERE session_id = ?
                AND kind IN ('summary', 'template_output')
                AND deleted_at IS NULL
            )
        `,
        params: [crypto.randomUUID(), content, now, now, sessionId, sessionId],
        expectedRowsAffected: 1,
      },
    ]);
  });
}

export function deleteEnhancedNote(enhancedNoteId: string): Promise<void> {
  return enqueueDatabaseWrite(`enhanced-note:${enhancedNoteId}`, async () => {
    const now = new Date().toISOString();
    await executeTransaction([
      {
        sql: `
          UPDATE session_documents
          SET deleted_at = ?, updated_at = ?
          WHERE id = ?
            AND kind IN ('summary', 'template_output')
            AND deleted_at IS NULL
        `,
        params: [now, now, enhancedNoteId],
      },
    ]);
  });
}

function mapEnhancedNoteRow(row: EnhancedNoteSqlRow): EnhancedNoteRecord {
  let content = row.body;
  if (content && row.body_format === "markdown") {
    try {
      content = JSON.stringify(md2json(content));
    } catch (error) {
      console.error("[session] failed to decode summary Markdown", error);
    }
  }

  return {
    id: row.id,
    sessionId: row.session_id,
    title: row.title,
    content,
    templateId: row.template_id,
    position: Number(row.sort_order),
  };
}
