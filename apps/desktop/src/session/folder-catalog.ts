import { commands as fsSyncCommands } from "@anlg/plugin-fs-sync";
import { commands } from "@anlg/plugin-session";

import { ancestorFolderPaths, normalizeFolderPath } from "./folders";
import { loadFolderPaths } from "./queries/folders";

import { liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { folderAsWritten } from "~/folders/names";
import { normalizeFolderIcon } from "~/session/folder-icon";
import { type TemplateIcon } from "~/templates/template-icon";

export async function ensureFolderCatalog(folderPath: string): Promise<string> {
  const path = requireNamedFolderPath(folderPath);
  await enqueueDatabaseWrite("folders", async () => {
    const result = await commands.ensureFolderCatalog({
      paths: ancestorFolderPaths(path),
    });
    if (result.status === "error") {
      throw new Error(result.error);
    }
  });
  return path;
}

export async function createNamedFolder(folderPath: string): Promise<string> {
  const path = await ensureFolderCatalog(
    folderAsWritten(
      await loadFolderPaths(),
      requireNamedFolderPath(folderPath),
    ),
  );
  const result = await fsSyncCommands.createFolder(path);
  if (result.status === "error") {
    throw new Error(result.error);
  }
  return path;
}

/**
 * Renames or moves a folder with everything in it, on disk too. `merge` joins
 * it with the folder already at the new path.
 */
export async function renameNamedFolder(
  oldFolderPath: string,
  newFolderPath: string,
  { merge = false } = {},
): Promise<string> {
  const oldPath = requireNamedFolderPath(oldFolderPath);
  const newPath = requireNamedFolderPath(newFolderPath);
  if (oldPath === newPath) {
    return newPath;
  }

  await enqueueDatabaseWrite("folders", async () => {
    const result = await commands.renameFolderCatalog({
      old_path: oldPath,
      new_path: newPath,
      merge,
    });
    if (result.status === "error") {
      throw new Error(result.error);
    }
  });

  return newPath;
}

/** Its notes and tasks stay, out of the folder; its materials are deleted. */
export async function deleteNamedFolder(folderPath: string): Promise<void> {
  const path = requireNamedFolderPath(folderPath);
  await enqueueDatabaseWrite("folders", async () => {
    const result = await commands.deleteFolderCatalog({ path });
    if (result.status === "error") {
      throw new Error(result.error);
    }
  });
}

export async function updateFolderInstructions(
  folderPath: string,
  instructions: string,
): Promise<void> {
  const path = await ensureFolderCatalog(folderPath);
  await enqueueDatabaseWrite("folders", async () => {
    const result = await commands.updateFolderInstructions({
      path,
      instructions,
    });
    if (result.status === "error") {
      throw new Error(result.error);
    }
  });
}

export async function updateFolderWorkspace(
  folderPath: string,
  workspaceId: string,
): Promise<void> {
  const path = await ensureFolderCatalog(folderPath);
  await enqueueDatabaseWrite("folders", async () => {
    const result = await commands.updateFolderWorkspace({
      path,
      workspace_id: workspaceId,
    });
    if (result.status === "error") {
      throw new Error(result.error);
    }
  });
}

export async function updateFolderIcon(
  folderPath: string,
  icon: TemplateIcon,
): Promise<void> {
  const path = requireNamedFolderPath(folderPath);
  const iconJson = JSON.stringify(normalizeFolderIcon(icon));
  await enqueueDatabaseWrite("folders", async () => {
    const result = await commands.updateFolderIcon({
      path,
      icon_json: iconJson,
    });
    if (result.status === "error") {
      throw new Error(result.error);
    }
  });
}

export async function loadFolderInstructions(
  folderPath: string,
): Promise<string> {
  const path = normalizeFolderPath(folderPath);
  if (!path) {
    return "";
  }

  const rows = await liveQueryClient.execute<{ instructions: string }>(
    `
      SELECT instructions
      FROM folders
      WHERE path = ?
        AND deleted_at IS NULL
      LIMIT 1
    `,
    [path],
  );
  return rows[0]?.instructions ?? "";
}

export function useFolderInstructions(folderPath: string): string {
  const { data = "" } = useLiveQuery<{ instructions: string }, string>({
    sql: `
      SELECT instructions
      FROM folders
      WHERE path = ?
        AND deleted_at IS NULL
      LIMIT 1
    `,
    params: [folderPath],
    enabled: folderPath.length > 0,
    mapRows: (rows) => rows[0]?.instructions ?? "",
  });
  return data;
}

export async function loadFolderWorkspaceId(
  folderPath: string,
): Promise<string> {
  const path = normalizeFolderPath(folderPath);
  if (!path) {
    return "";
  }

  const rows = await liveQueryClient.execute<{ workspace_id: string }>(
    `
      SELECT workspace_id
      FROM folders
      WHERE path = ?
        AND deleted_at IS NULL
      LIMIT 1
    `,
    [path],
  );
  return rows[0]?.workspace_id ?? "";
}

export function useFolderWorkspaceId(folderPath: string): string {
  const { data = "" } = useLiveQuery<{ workspace_id: string }, string>({
    sql: `
      SELECT workspace_id
      FROM folders
      WHERE path = ?
        AND deleted_at IS NULL
      LIMIT 1
    `,
    params: [folderPath],
    enabled: folderPath.length > 0,
    mapRows: (rows) => rows[0]?.workspace_id ?? "",
  });
  return data;
}

function requireNamedFolderPath(value: string): string {
  const normalized = normalizeFolderPath(value);
  if (!normalized) {
    throw new Error("invalid folder path");
  }
  return normalized;
}
