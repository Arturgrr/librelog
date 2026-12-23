import { useMemo } from "react";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { ensureFolderCatalog } from "~/session/folder-catalog";
import { ancestorFolderPaths } from "~/session/folders";
import { addSessionTags, parseTagList } from "~/tags/queries";

/** What a folder gives to its notes: tags they start with, and a template. */
export type FolderDefaults = {
  path: string;
  tags: string[];
  templateId: string;
};

type FolderDefaultsRow = {
  path: string;
  default_tags_json: string;
  default_template_id: string;
};

const NONE: FolderDefaults[] = [];

const FOLDER_DEFAULTS_SQL = `
  SELECT path, default_tags_json, default_template_id
  FROM folders
  WHERE deleted_at IS NULL
    AND (default_tags_json <> '[]' OR default_template_id <> '')
  ORDER BY path
`;

function mapRow(row: FolderDefaultsRow): FolderDefaults {
  return {
    path: row.path,
    tags: parseTagList(row.default_tags_json),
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
        tags: [],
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
  tags,
  templateId,
}: FolderDefaults): Promise<void> {
  await ensureFolderCatalog(path);
  await enqueueDatabaseWrite("folders", () =>
    executeTransaction([
      {
        sql: `UPDATE folders
              SET default_tags_json = ?, default_template_id = ?, updated_at = ?
              WHERE path = ? AND deleted_at IS NULL`,
        params: [
          JSON.stringify(tags),
          templateId,
          new Date().toISOString(),
          path,
        ],
      },
    ]),
  );
}

/** Gives a new note the tags its folder, and the ones above, start with. */
export async function addFolderTags(sessionId: string, path: string) {
  const tags = (await loadInheritedDefaults(path)).flatMap(
    (folder) => folder.tags,
  );
  if (tags.length) await addSessionTags(sessionId, [...new Set(tags)]);
}
