import { useMemo } from "react";

import { SUMMARY_ACTION_ITEM_SOURCE } from "./sync";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { useConfigValue } from "~/shared/config";
import { useCurrentDay } from "~/shared/hooks/useCurrentDay";
import { parseTagList } from "~/tags/queries";

/** Tasks someone wrote, which belong to no note. */
const USER_ACTION_ITEM_SOURCE = "user";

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
  folderPath: string;
  /** Its own tags; the ones it takes from its note are in `noteTags`. */
  tags: string[];
  noteTags: string[];
};

export type ActionItemFilter = {
  status: "open" | "done";
  mine: boolean;
};

export type ActionItemGroupBy = "due" | "folder" | "tag" | "note";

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
  folder_path: string;
  tags_json: string;
  note_tags_json: string;
};

const EMPTY: ActionItem[] = [];

// Trashed meetings have deleted_at set too, so this join hides them.
const ACTION_ITEM_SQL = `
  SELECT
    item.id,
    item.session_id,
    COALESCE(session.title, '') AS session_title,
    COALESCE(NULLIF(session.started_at, ''), session.created_at, item.created_at) AS session_date,
    item.text,
    item.status,
    item.due_at,
    item.assignee_human_id,
    COALESCE(NULLIF(human.name, ''), item.assignee_name) AS owner_name,
    item.source_ms,
    COALESCE(session.folder_path, '') AS folder_path,
    (
      SELECT json_group_array(tag.name)
      FROM item_tags AS link
      JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
      WHERE link.item_type = 'task' AND link.item_id = item.id
    ) AS tags_json,
    (
      SELECT json_group_array(tag.name)
      FROM session_tags AS link
      JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
      WHERE link.session_id = item.session_id AND link.deleted_at IS NULL
    ) AS note_tags_json
  FROM action_items AS item
  LEFT JOIN sessions AS session
    ON session.id = item.session_id
    AND session.deleted_at IS NULL
    AND session.sensitive = 0
  LEFT JOIN humans AS human
    ON human.id = item.assignee_human_id
    AND human.deleted_at IS NULL
  WHERE item.deleted_at IS NULL
    AND (
      (item.source_type = '${SUMMARY_ACTION_ITEM_SOURCE}' AND session.id IS NOT NULL)
      OR (item.source_type = '${USER_ACTION_ITEM_SOURCE}' AND item.session_id = '')
    )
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
    folderPath: row.folder_path,
    tags: parseTagList(row.tags_json),
    noteTags: parseTagList(row.note_tags_json),
  };
}

export function useActionItems(): ActionItem[] {
  const inheritTags = useConfigValue("tasks_inherit_note_tags");
  const { data = EMPTY } = useLiveQuery<ActionItemRow, ActionItem[]>({
    sql: `${ACTION_ITEM_SQL} ORDER BY session_date DESC, item.source_order, item.id`,
    mapRows: (rows) => rows.map(mapRow),
  });
  return useMemo(
    () =>
      inheritTags ? data : data.map((item) => ({ ...item, noteTags: [] })),
    [data, inheritTags],
  );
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

export function actionItemTags(item: ActionItem): string[] {
  return [...new Set([...item.tags, ...item.noteTags])].sort();
}

const DUE_GROUPS: DueGroup[] = ["overdue", "today", "upcoming", "none"];

/** The items under what each group stands for; "" is the group with nothing. */
export function groupActionItems(
  items: ActionItem[],
  by: ActionItemGroupBy,
  today: string,
): { key: string; items: ActionItem[] }[] {
  const keyOf = (item: ActionItem) => {
    switch (by) {
      case "due":
        return dueGroup(item.dueAt, today);
      case "folder":
        return item.folderPath;
      case "tag":
        return actionItemTags(item)[0] ?? "";
      case "note":
        return item.sessionId;
    }
  };
  const groups = new Map<string, ActionItem[]>();
  for (const item of items) {
    const key = keyOf(item);
    groups.set(key, [...(groups.get(key) ?? []), item]);
  }
  const keys =
    by === "due"
      ? DUE_GROUPS.filter((key) => groups.has(key))
      : by === "note"
        ? [...groups.keys()].sort((a, b) => Number(!a) - Number(!b))
        : [...groups.keys()].sort(
            (a, b) => Number(!a) - Number(!b) || a.localeCompare(b),
          );
  return keys.map((key) => ({ key, items: groups.get(key)! }));
}

export function localIsoDate(date: Date): string {
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

export function useDueTaskCount(): number {
  useCurrentDay();
  const today = localIsoDate(new Date());
  return useActionItems().filter(
    (item) => !item.done && item.dueAt !== "" && item.dueAt <= today,
  ).length;
}

export function addActionItem(
  text: string,
  { dueAt, ownerHumanId }: { dueAt: string; ownerHumanId: string },
) {
  return enqueueDatabaseWrite("tasks", () =>
    executeTransaction([
      {
        sql: `INSERT INTO action_items
          (id, source_type, assignee_human_id, text, due_at, created_by, updated_by)
          VALUES (?, ?, ?, ?, ?, ?, ?)`,
        params: [
          crypto.randomUUID(),
          USER_ACTION_ITEM_SOURCE,
          ownerHumanId,
          text,
          dueAt,
          ownerHumanId,
          ownerHumanId,
        ],
      },
    ]),
  );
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
  return enqueueDatabaseWrite("tasks", () =>
    executeTransaction([
      {
        sql: `UPDATE action_items SET deleted_at = ?, updated_at = ? WHERE id = ?`,
        params: [now, now, id],
      },
      {
        sql: `DELETE FROM item_tags WHERE item_type = 'task' AND item_id = ?`,
        params: [id],
      },
    ]),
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
