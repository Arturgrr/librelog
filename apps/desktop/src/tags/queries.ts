import { useMemo } from "react";

import { buildTagTree, isUnderTag, moveTagName, type TagNode } from "./names";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

/** What besides notes can have tags of its own. */
export type TaggedItemType = "task" | "capture" | "dictation" | "template";

export type TagUse = {
  tag: string;
  noteId: string | null;
  itemType: TaggedItemType | null;
  itemId: string | null;
};

type TagUseRow = {
  name: string;
  session_id: string | null;
  item_type: TaggedItemType | null;
  item_id: string | null;
};

const NO_USES: TagUse[] = [];
const NO_TAGS: string[] = [];

const tagUsesSql = (sessions: string) => `
  SELECT tag.name, link.session_id, NULL AS item_type, NULL AS item_id
  FROM session_tags AS link
  JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
  JOIN sessions AS session
    ON session.id = link.session_id ${sessions}
  WHERE link.deleted_at IS NULL AND tag.name <> ''
  UNION
  SELECT tag.name, NULL, item.item_type, item.item_id
  FROM item_tags AS item
  JOIN tags AS tag ON tag.id = item.tag_id AND tag.deleted_at IS NULL
  WHERE tag.name <> ''
`;
const TAG_USES_SQL = tagUsesSql("AND session.deleted_at IS NULL");
// A note in the trash keeps its tags up to date, for when it is restored.
const ALL_TAG_USES_SQL = tagUsesSql("");

function mapTagUse(row: TagUseRow): TagUse {
  return {
    tag: row.name,
    noteId: row.session_id,
    itemType: row.item_type,
    itemId: row.item_id,
  };
}

export function useTagUses(): TagUse[] {
  const { data = NO_USES } = useLiveQuery<TagUseRow, TagUse[]>({
    sql: TAG_USES_SQL,
    mapRows: (rows) => rows.map(mapTagUse),
  });
  return data;
}

async function loadTagUses(sql = TAG_USES_SQL): Promise<TagUse[]> {
  const rows = await liveQueryClient.execute<TagUseRow>(sql);
  return rows.map(mapTagUse);
}

export async function loadTagTree(): Promise<TagNode[]> {
  return buildTagTree(await loadTagUses());
}

export function useTagTree(): TagNode[] {
  const uses = useTagUses();
  return useMemo(() => buildTagTree(uses), [uses]);
}

/** The tags of every item of a type, by the item's id. */
export function useItemTags(type: TaggedItemType): Map<string, string[]> {
  const uses = useTagUses();
  return useMemo(() => {
    const tags = new Map<string, string[]>();
    for (const use of uses) {
      if (use.itemType !== type || !use.itemId) continue;
      tags.set(use.itemId, [...(tags.get(use.itemId) ?? []), use.tag]);
    }
    return tags;
  }, [type, uses]);
}

export function useSessionTags(sessionId: string): string[] {
  const { data = NO_TAGS } = useLiveQuery<{ name: string }, string[]>({
    sql: `
      SELECT DISTINCT tag.name
      FROM session_tags AS link
      JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
      WHERE link.session_id = ? AND link.deleted_at IS NULL
      ORDER BY tag.name
    `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows.map((row) => row.name),
  });
  return sessionId ? data : NO_TAGS;
}

type Statement = { sql: string; params: unknown[] };

// A tag's id is its name, as the summary's own tags are saved.
function upsertTag(tag: string, now: string): Statement {
  return {
    sql: `
      INSERT INTO tags (id, name, created_at, updated_at) VALUES (?, ?, ?, ?)
      ON CONFLICT(id) DO UPDATE SET
        name = excluded.name, updated_at = excluded.updated_at, deleted_at = NULL
      WHERE tags.deleted_at IS NOT NULL OR tags.name <> excluded.name
    `,
    params: [tag, tag, now, now],
  };
}

function linkSession(sessionId: string, tag: string, now: string): Statement {
  return {
    sql: `
      INSERT INTO session_tags (
        id, owner_user_id, session_id, tag_id, created_at, updated_at
      )
      SELECT id || ':' || ?, owner_user_id, id, ?, ?, ? FROM sessions WHERE id = ?
      ON CONFLICT(id) DO UPDATE SET
        tag_id = excluded.tag_id, updated_at = excluded.updated_at, deleted_at = NULL
    `,
    params: [tag, tag, now, now, sessionId],
  };
}

const TAG_IDS_BY_NAME = `SELECT id FROM tags WHERE name = ?`;

function unlinkSession(sessionId: string, tag: string, now: string): Statement {
  return {
    sql: `
      UPDATE session_tags SET deleted_at = ?, updated_at = ?
      WHERE session_id = ? AND deleted_at IS NULL
        AND tag_id IN (${TAG_IDS_BY_NAME})
    `,
    params: [now, now, sessionId, tag],
  };
}

function linkItem(type: TaggedItemType, id: string, tag: string): Statement {
  return {
    sql: `INSERT OR IGNORE INTO item_tags (item_type, item_id, tag_id) VALUES (?, ?, ?)`,
    params: [type, id, tag],
  };
}

function unlinkItem(type: TaggedItemType, id: string, tag: string): Statement {
  return {
    sql: `
      DELETE FROM item_tags
      WHERE item_type = ? AND item_id = ? AND tag_id IN (${TAG_IDS_BY_NAME})
    `,
    params: [type, id, tag],
  };
}

function writeTags(statements: Statement[]): Promise<void> {
  if (statements.length === 0) return Promise.resolve();
  return enqueueDatabaseWrite("tags", async () => {
    await executeTransaction(statements);
  });
}

export async function addSessionTags(
  sessionId: string,
  tags: readonly string[],
): Promise<void> {
  if (tags.length === 0) return;
  const now = new Date().toISOString();
  await writeTags(
    tags.flatMap((tag) => [
      upsertTag(tag, now),
      linkSession(sessionId, tag, now),
    ]),
  );
  // Loaded late: the automations read tags too.
  const { runTaggedAutomations } = await import("~/automations/engine");
  await runTaggedAutomations(sessionId);
}

export async function loadSessionTags(sessionId: string): Promise<string[]> {
  const rows = await liveQueryClient.execute<{ name: string }>(
    `
      SELECT tag.name
      FROM session_tags AS link
      JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL
      WHERE link.session_id = ? AND link.deleted_at IS NULL
    `,
    [sessionId],
  );
  return rows.map(({ name }) => name);
}

export function removeSessionTag(sessionId: string, tag: string) {
  return writeTags([unlinkSession(sessionId, tag, new Date().toISOString())]);
}

export function addItemTags(
  type: TaggedItemType,
  id: string,
  tags: readonly string[],
) {
  const now = new Date().toISOString();
  return writeTags(
    tags.flatMap((tag) => [upsertTag(tag, now), linkItem(type, id, tag)]),
  );
}

export function removeItemTag(type: TaggedItemType, id: string, tag: string) {
  return writeTags([unlinkItem(type, id, tag)]);
}

function dropTag(tag: string, now: string): Statement {
  return {
    sql: `UPDATE tags SET deleted_at = ?, updated_at = ? WHERE name = ? AND deleted_at IS NULL`,
    params: [now, now, tag],
  };
}

function rewriteFolderTags(
  rows: { id: string; default_tags_json: string }[],
  change: (tag: string) => string | null,
  now: string,
): Statement[] {
  return rows.flatMap((row) => {
    const tags = parseTagList(row.default_tags_json);
    const next = [
      ...new Set(tags.map(change).filter((tag): tag is string => tag !== null)),
    ];
    return next.join("\n") === tags.join("\n")
      ? []
      : [
          {
            sql: `UPDATE folders SET default_tags_json = ?, updated_at = ? WHERE id = ?`,
            params: [JSON.stringify(next), now, row.id],
          },
        ];
  });
}

/**
 * Turns `from` and its subtags into `to`, on everything that has them. When
 * `to` exists the two become one.
 */
export async function moveTag(from: string, to: string): Promise<void> {
  if (from === to) return;
  await changeTags(from, (tag) => moveTagName(tag, from, to));
}

/** Takes the tag and its subtags off everything; nothing else is deleted. */
export async function deleteTag(tag: string): Promise<void> {
  await changeTags(tag, () => null);
}

async function changeTags(
  root: string,
  change: (tag: string) => string | null,
): Promise<void> {
  const [uses, folders] = await Promise.all([
    loadTagUses(ALL_TAG_USES_SQL),
    liveQueryClient.execute<{ id: string; default_tags_json: string }>(
      `SELECT id, default_tags_json FROM folders WHERE default_tags_json <> '[]'`,
    ),
  ]);
  const now = new Date().toISOString();
  const affected = uses.filter((use) => isUnderTag(use.tag, root));
  const moved = affected.filter((use) => change(use.tag) !== use.tag);
  const names = [...new Set(affected.map((use) => use.tag))];
  const kept = names.map(change).filter((tag): tag is string => tag !== null);
  await writeTags([
    ...[...new Set(kept)].map((tag) => upsertTag(tag, now)),
    // Every old link goes before any new one: a tag moved inside itself ends
    // up with the name one of its subtags had.
    ...moved.map(({ tag, noteId, itemType, itemId }) =>
      noteId
        ? unlinkSession(noteId, tag, now)
        : unlinkItem(itemType!, itemId!, tag),
    ),
    ...moved.flatMap(({ tag, noteId, itemType, itemId }) => {
      const next = change(tag);
      if (!next) return [];
      return [
        noteId
          ? linkSession(noteId, next, now)
          : linkItem(itemType!, itemId!, next),
      ];
    }),
    ...rewriteFolderTags(
      folders,
      (tag) => (isUnderTag(tag, root) ? change(tag) : tag),
      now,
    ),
    ...names
      .filter((name) => !kept.includes(name))
      .map((name) => dropTag(name, now)),
  ]);
  const { renameWorkflowTags } = await import("~/automations/workflows");
  await renameWorkflowTags((tag) =>
    isUnderTag(tag, root) ? change(tag) : tag,
  );
}

export function parseTagList(json: unknown): string[] {
  try {
    const value: unknown =
      typeof json === "string" ? JSON.parse(json) : (json ?? []);
    return Array.isArray(value)
      ? value.filter((tag): tag is string => typeof tag === "string")
      : [];
  } catch {
    return [];
  }
}
