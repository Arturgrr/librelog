import { useMemo } from "react";

import { addSessionFolders } from "./membership";
import { inFolder } from "./names";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { ensureFolderCatalog } from "~/session/folder-catalog";
import { ancestorFolderPaths } from "~/session/folders";
import { parseFolderList } from "~/sidebar/item-fields";

/** What a folder gives to its notes: folders they start in too, and a template. */
export type FolderDefaults = {
  path: string;
  folders: string[];
  templateId: string;
};

type FolderDefaultsRow = {
  path: string;
  default_folders_json: string;
  default_template_id: string;
};

const NONE: FolderDefaults[] = [];

const FOLDER_DEFAULTS_SQL = `
  SELECT path, default_folders_json, default_template_id
  FROM folders
  WHERE deleted_at IS NULL
    AND (default_folders_json <> '[]' OR default_template_id <> '')
  ORDER BY path
`;

function mapRow(row: FolderDefaultsRow): FolderDefaults {
  return {
    path: row.path,
    folders: parseFolderList(row.default_folders_json),
    templateId: row.default_template_id,
  };
}

/** Only the folders that give something. */
export function useFoldersWithDefaults(): FolderDefaults[] {
  const { data = NONE } = useLiveQuery<FolderDefaultsRow, FolderDefaults[]>({
    sql: FOLDER_DEFAULTS_SQL,
    mapRows: (rows) => rows.map(mapRow),
  });
  return data;
}

export function useFolderDefaults(path: string): FolderDefaults {
  const folders = useFoldersWithDefaults();
  return useMemo(
    () =>
      folders.find((folder) => folder.path === path) ?? {
        path,
        folders: [],
        templateId: "",
      },
    [folders, path],
  );
}

/** A folder's own and the ones above it, the closest last. */
export async function loadInheritedDefaults(
  path: string,
): Promise<FolderDefaults[]> {
  const rows =
    await liveQueryClient.execute<FolderDefaultsRow>(FOLDER_DEFAULTS_SQL);
  const paths = ancestorFolderPaths(path);
  return rows.filter((row) => paths.includes(row.path)).map(mapRow);
}

export async function setFolderDefaults({
  path,
  folders,
  templateId,
}: FolderDefaults): Promise<void> {
  await ensureFolderCatalog(path);
  await enqueueDatabaseWrite("folders", () =>
    executeTransaction([
      {
        sql: `UPDATE folders
              SET default_folders_json = ?, default_template_id = ?, updated_at = ?
              WHERE path = ? AND deleted_at IS NULL`,
        params: [
          JSON.stringify(folders),
          templateId,
          new Date().toISOString(),
          path,
        ],
      },
    ]),
  );
}

/** Puts a new note in the folders its own, and the ones above, start with. */
export async function addDefaultFolders(sessionId: string, path: string) {
  const folders = (await loadInheritedDefaults(path)).flatMap(
    (folder) => folder.folders,
  );
  await addSessionFolders(
    sessionId,
    [...new Set(folders)].filter((folder) => !inFolder([path], folder)),
  );
}
