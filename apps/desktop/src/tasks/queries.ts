import { SUMMARY_ACTION_ITEM_SOURCE } from "./sync";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

export type ActionItem = {
  id: string;
  sessionId: string;
  sessionTitle: string;
  sessionDate: string;
  text: string;
  done: boolean;
  dueAt: string;
  ownerHumanId: string;
  ownerName: string;
  sourceMs: number | null;
};

export type ActionItemFilter = {
  status: "open" | "done";
  mine: boolean;
  sessionId: string | null;
};

type ActionItemRow = {
  id: string;
  session_id: string;
  session_title: string;
  session_date: string;
  text: string;
  status: string;
  due_at: string;
  assignee_human_id: string;
  owner_name: string;
  source_ms: number | null;
};

const EMPTY: ActionItem[] = [];

// Trashed meetings have deleted_at set too, so this join hides them.
const ACTION_ITEM_SQL = `
  SELECT
    item.id,
    item.session_id,
    session.title AS session_title,
    COALESCE(NULLIF(session.started_at, ''), session.created_at) AS session_date,
    item.text,
    item.status,
    item.due_at,
    item.assignee_human_id,
    COALESCE(NULLIF(human.name, ''), item.assignee_name) AS owner_name,
    item.source_ms
  FROM action_items AS item
  JOIN sessions AS session
    ON session.id = item.session_id
    AND session.deleted_at IS NULL
    AND session.sensitive = 0
  LEFT JOIN humans AS human
    ON human.id = item.assignee_human_id
    AND human.deleted_at IS NULL
  WHERE item.source_type = '${SUMMARY_ACTION_ITEM_SOURCE}'
    AND item.deleted_at IS NULL
`;

function mapRow(row: ActionItemRow): ActionItem {
  return {
    id: row.id,
    sessionId: row.session_id,
    sessionTitle: row.session_title,
    sessionDate: row.session_date,
    text: row.text,
    done: row.status === "done",
    dueAt: row.due_at,
    ownerHumanId: row.assignee_human_id,
    ownerName: row.owner_name,
    sourceMs:
      row.source_ms === null || row.source_ms === undefined
        ? null
        : Number(row.source_ms),
  };
}

export function useActionItems(): ActionItem[] {
  const { data = EMPTY } = useLiveQuery<ActionItemRow, ActionItem[]>({
    sql: `${ACTION_ITEM_SQL} ORDER BY session_date DESC, item.source_order, item.id`,
    mapRows: (rows) => rows.map(mapRow),
  });
  return data;
}

export function useSessionActionItems(sessionId: string | null): ActionItem[] {
  const { data = EMPTY } = useLiveQuery<ActionItemRow, ActionItem[]>({
    sql: `${ACTION_ITEM_SQL} AND item.session_id = ? ORDER BY item.source_order, item.id`,
    params: [sessionId ?? ""],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows.map(mapRow),
  });
  return sessionId ? data : EMPTY;
}

/** Open items first sorted by due date (undated last), done items newest meeting first. */
export function filterActionItems(
  items: ActionItem[],
  filter: ActionItemFilter,
  selfHumanId: string | null,
): ActionItem[] {
  return items
    .filter((item) => item.done === (filter.status === "done"))
    .filter(
      (item) =>
        !filter.mine ||
        (selfHumanId !== null && item.ownerHumanId === selfHumanId),
    )
    .filter((item) => !filter.sessionId || item.sessionId === filter.sessionId)
    .sort((left, right) => {
      if (filter.status === "open") {
        if (left.dueAt !== right.dueAt) {
          if (!left.dueAt) return 1;
          if (!right.dueAt) return -1;
          return left.dueAt.localeCompare(right.dueAt);
        }
      }
      return right.sessionDate.localeCompare(left.sessionDate);
    });
}

export type DueGroup = "overdue" | "today" | "upcoming" | "none";

export function dueGroup(dueAt: string, today: string): DueGroup {
  if (!dueAt) return "none";
  if (dueAt < today) return "overdue";
  return dueAt === today ? "today" : "upcoming";
}

function writeItem(id: string, sql: string, params: unknown[]) {
  return enqueueDatabaseWrite("tasks", () =>
    executeTransaction([{ sql, params: [...params, id] }]),
  );
}

export function setActionItemDone(id: string, done: boolean) {
  const now = new Date().toISOString();
  return writeItem(
    id,
    `UPDATE action_items
     SET status = ?, completed_at = ?, updated_at = ?
     WHERE id = ?`,
    [done ? "done" : "todo", done ? now : null, now],
  );
}

export async function updateActionItem(
  id: string,
  changes: {
    text: string;
    ownerName: string;
    ownerIsMe: boolean;
    dueAt: string;
  },
  selfHumanId: string | null,
) {
  const ownerHumanId = changes.ownerIsMe
    ? (selfHumanId ?? "")
    : await findHumanIdByName(changes.ownerName);
  const now = new Date().toISOString();
  return writeItem(
    id,
    `UPDATE action_items
     SET text = ?, assignee_name = ?, assignee_human_id = ?, due_at = ?,
       metadata_json = json_set(
         CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
         '$.edited', json('true')
       ),
       updated_at = ?
     WHERE id = ?`,
    [changes.text, changes.ownerName, ownerHumanId, changes.dueAt, now],
  );
}

export function deleteActionItem(id: string) {
  const now = new Date().toISOString();
  return writeItem(
    id,
    `UPDATE action_items SET deleted_at = ?, updated_at = ? WHERE id = ?`,
    [now, now],
  );
}

async function findHumanIdByName(name: string): Promise<string> {
  const trimmed = name.trim();
  if (!trimmed) return "";
  const rows = await liveQueryClient.execute<{ id: string }>(
    `SELECT id FROM humans
     WHERE deleted_at IS NULL AND lower(trim(name)) = lower(?)
     LIMIT 2`,
    [trimmed],
  );
  return rows.length === 1 ? rows[0]!.id : "";
}
