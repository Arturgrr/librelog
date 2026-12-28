import { useMemo } from "react";

import { folderForTag, inFolder } from "./names";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { ensureFolderCatalog } from "~/session/folder-catalog";
import { loadFolderPaths } from "~/session/queries/folders";

/** What besides notes can be in folders of its own. */
export type FiledItemType = "task" | "capture" | "dictation" | "template";

const NONE: string[] = [];

type SessionFolderRow = { folder_path: string };

// The main folder first: it gives the note its template and context.
const SESSION_FOLDERS_SQL = `
  SELECT folder_path FROM (
    SELECT 0 AS place, folder_path FROM sessions WHERE id = ?1
    UNION ALL
    SELECT 1, folder_path FROM session_extra_folders WHERE session_id = ?1
  )
  WHERE folder_path <> ''
  ORDER BY place, folder_path
`;

export function useSessionFolders(sessionId: string): string[] {
  const { data = NONE } = useLiveQuery<SessionFolderRow, string[]>({
    sql: SESSION_FOLDERS_SQL,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows.map((row) => row.folder_path),
  });
  return sessionId ? data : NONE;
}

export async function loadSessionFolders(sessionId: string): Promise<string[]> {
  const rows = await liveQueryClient.execute<SessionFolderRow>(
    SESSION_FOLDERS_SQL,
    [sessionId],
  );
  return rows.map((row) => row.folder_path);
}

/** Puts the note in the folders too. A note in none gets the first as main. */
export async function addSessionFolders(
  sessionId: string,
  paths: readonly string[],
): Promise<void> {
  if (paths.length === 0) return;
  for (const path of paths) await ensureFolderCatalog(path);
  const now = new Date().toISOString();
  await enqueueDatabaseWrite(`session:${sessionId}`, () =>
    executeTransaction(
      paths.flatMap((path) => [
        {
          sql: `
            UPDATE sessions SET folder_path = ?, updated_at = ?
            WHERE id = ? AND deleted_at IS NULL AND folder_path = ''
              AND NOT EXISTS (
                SELECT 1 FROM session_extra_folders WHERE session_id = sessions.id
              )
          `,
          params: [path, now, sessionId],
        },
        {
          sql: `
            INSERT OR IGNORE INTO session_extra_folders (session_id, folder_path)
            SELECT id, ? FROM sessions
            WHERE id = ? AND deleted_at IS NULL AND folder_path <> ?
          `,
          params: [path, sessionId, path],
        },
      ]),
    ),
  );
  await tellAutomations(sessionId);
}

/** Puts the note where `#tags` say, making the folders that don't exist. */
export async function fileSessionByTags(
  sessionId: string,
  tags: readonly string[],
): Promise<void> {
  const folders = await loadFolderPaths();
  const paths = tags
    .map((tag) => folderForTag(folders, tag))
    .filter((path): path is string => path !== null);
  const current = await loadSessionFolders(sessionId);
  await addSessionFolders(
    sessionId,
    [...new Set(paths)].filter((path) => !inFolder(current, path)),
  );
}

/** Takes the note out of the folder; the next one it is in becomes its main. */
export async function removeSessionFolder(
  sessionId: string,
  path: string,
): Promise<void> {
  const now = new Date().toISOString();
  await enqueueDatabaseWrite(`session:${sessionId}`, () =>
    executeTransaction([
      {
        sql: `DELETE FROM session_extra_folders WHERE session_id = ? AND folder_path = ?`,
        params: [sessionId, path],
      },
      {
        sql: `
          UPDATE sessions
          SET folder_path = COALESCE((
              SELECT MIN(extra.folder_path) FROM session_extra_folders AS extra
              WHERE extra.session_id = sessions.id
            ), ''),
            updated_at = ?
          WHERE id = ? AND folder_path = ?
        `,
        params: [now, sessionId, path],
      },
      {
        sql: `
          DELETE FROM session_extra_folders
          WHERE session_id = ?1
            AND folder_path = (SELECT folder_path FROM sessions WHERE id = ?1)
        `,
        params: [sessionId],
      },
    ]),
  );
}

export async function tellAutomations(sessionId: string): Promise<void> {
  // Loaded late: the automations read folders too.
  const { runTaggedAutomations } = await import("~/automations/engine");
  await runTaggedAutomations(sessionId);
}

type ItemFolderRow = { item_id: string; folder_path: string };

const NO_ITEMS = new Map<string, string[]>();

/** The folders of every item of a type, by the item's id. */
export function useItemFolders(type: FiledItemType): Map<string, string[]> {
  const { data } = useLiveQuery<ItemFolderRow, ItemFolderRow[]>({
    sql: `
      SELECT item_id, folder_path FROM item_folders
      WHERE item_type = ? ORDER BY folder_path
    `,
    params: [type],
  });
  return useMemo(() => {
    if (!data?.length) return NO_ITEMS;
    const folders = new Map<string, string[]>();
    for (const { item_id, folder_path } of data) {
      folders.set(item_id, [...(folders.get(item_id) ?? []), folder_path]);
    }
    return folders;
  }, [data]);
}

export async function addItemFolder(
  type: FiledItemType,
  id: string,
  path: string,
): Promise<void> {
  await ensureFolderCatalog(path);
  await enqueueDatabaseWrite("folders", () =>
    executeTransaction([
      {
        sql: `INSERT OR IGNORE INTO item_folders (item_type, item_id, folder_path) VALUES (?, ?, ?)`,
        params: [type, id, path],
      },
    ]),
  );
}

export async function removeItemFolder(
  type: FiledItemType,
  id: string,
  path: string,
): Promise<void> {
  await enqueueDatabaseWrite("folders", () =>
    executeTransaction([
      {
        sql: `DELETE FROM item_folders WHERE item_type = ? AND item_id = ? AND folder_path = ?`,
        params: [type, id, path],
      },
    ]),
  );
}
