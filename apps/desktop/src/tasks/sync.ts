import { actionItemKey, type ExtractedActionItem } from "./extract";

import { executeTransaction, liveQueryClient } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

export const SUMMARY_ACTION_ITEM_SOURCE = "meeting_summary";

export type StoredActionItem = {
  id: string;
  status: string;
  text: string;
  extractedText: string;
  edited: boolean;
  deleted: boolean;
};

export type ActionItemSyncPlan = {
  insert: Array<{ item: ExtractedActionItem; order: number }>;
  update: Array<{ id: string; item: ExtractedActionItem; order: number }>;
  remove: string[];
};

/**
 * Matches a regenerated summary's items to the stored ones by their text, so
 * a regeneration adds no duplicates and keeps done states, edits and
 * deletions. Stored items the new summary no longer lists go away unless the
 * user finished or edited them.
 */
export function planActionItemSync(
  stored: StoredActionItem[],
  extracted: ExtractedActionItem[],
): ActionItemSyncPlan {
  const byKey = new Map<string, StoredActionItem[]>();
  for (const item of stored) {
    for (const key of new Set([
      actionItemKey(item.extractedText),
      actionItemKey(item.text),
    ])) {
      if (!key) continue;
      byKey.set(key, [...(byKey.get(key) ?? []), item]);
    }
  }

  const matched = new Set<string>();
  const plan: ActionItemSyncPlan = { insert: [], update: [], remove: [] };
  extracted.forEach((item, order) => {
    const match = byKey
      .get(actionItemKey(item.text))
      ?.find((candidate) => !matched.has(candidate.id));
    if (!match) {
      plan.insert.push({ item, order });
      return;
    }
    matched.add(match.id);
    if (!match.deleted && !match.edited) {
      plan.update.push({ id: match.id, item, order });
    }
  });
  for (const item of stored) {
    if (
      !matched.has(item.id) &&
      !item.deleted &&
      !item.edited &&
      item.status !== "done"
    ) {
      plan.remove.push(item.id);
    }
  }
  return plan;
}

type StoredRow = {
  id: string;
  status: string;
  text: string;
  metadata_json: string;
  deleted_at: string | null;
};

export function parseActionItemMetadata(value: unknown): {
  extracted_text?: string;
  edited?: boolean;
  closed_by?: string;
} {
  if (typeof value !== "string" || !value) return {};
  try {
    const parsed: unknown = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, never>)
      : {};
  } catch {
    return {};
  }
}

export async function saveExtractedActionItems({
  sessionId,
  items,
  addressedPreviousIds,
}: {
  sessionId: string;
  items: ExtractedActionItem[];
  addressedPreviousIds: string[];
}) {
  await enqueueDatabaseWrite("tasks", async () => {
    const rows = await liveQueryClient.execute<StoredRow>(
      `SELECT id, status, text, metadata_json, deleted_at
       FROM action_items
       WHERE source_type = ? AND source_id = ?`,
      [SUMMARY_ACTION_ITEM_SOURCE, sessionId],
    );
    const plan = planActionItemSync(
      rows.map((row) => {
        const metadata = parseActionItemMetadata(row.metadata_json);
        return {
          id: row.id,
          status: row.status,
          text: row.text,
          extractedText: metadata.extracted_text ?? row.text,
          edited: metadata.edited === true,
          deleted: row.deleted_at !== null,
        };
      }),
      items,
    );
    const now = new Date().toISOString();
    const statements: Array<{ sql: string; params: unknown[] }> = [
      ...plan.insert.map(({ item, order }) => ({
        sql: `
          INSERT INTO action_items (
            id, workspace_id, session_id, source_type, source_id, source_order,
            assignee_human_id, assignee_name, status, text, body_json, due_at,
            source_ms, created_by, updated_by, metadata_json, created_at, updated_at
          )
          SELECT ?, workspace_id, id, ?, id, ?, ?, ?, 'todo', ?, '{}', ?, ?,
            owner_user_id, owner_user_id, ?, ?, ?
          FROM sessions
          WHERE id = ? AND deleted_at IS NULL
        `,
        params: [
          crypto.randomUUID(),
          SUMMARY_ACTION_ITEM_SOURCE,
          order,
          item.ownerHumanId,
          item.ownerName,
          item.text,
          item.dueAt,
          item.sourceMs,
          JSON.stringify({ extracted_text: item.text }),
          now,
          now,
          sessionId,
        ],
      })),
      ...plan.update.map(({ id, item, order }) => ({
        sql: `
          UPDATE action_items
          SET source_order = ?, assignee_human_id = ?, assignee_name = ?,
            text = ?, due_at = ?, source_ms = ?,
            metadata_json = json_set(
              CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
              '$.extracted_text', ?
            ),
            updated_at = ?
          WHERE id = ?
        `,
        params: [
          order,
          item.ownerHumanId,
          item.ownerName,
          item.text,
          item.dueAt,
          item.sourceMs,
          item.text,
          now,
          id,
        ],
      })),
      ...plan.remove.map((id) => ({
        sql: `UPDATE action_items SET deleted_at = ?, updated_at = ? WHERE id = ?`,
        params: [now, now, id],
      })),
      ...addressedPreviousIds.map((id) => ({
        sql: `
          UPDATE action_items
          SET status = 'done', completed_at = ?, updated_at = ?,
            metadata_json = json_set(
              CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
              '$.closed_by', ?
            )
          WHERE id = ? AND status <> 'done' AND deleted_at IS NULL
        `,
        params: [now, now, sessionId, id],
      })),
    ];
    if (statements.length > 0) await executeTransaction(statements);
  });
}
