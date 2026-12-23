import { commands } from "~/types/tauri.gen";

let dataFolder: string | null = null;

export async function initializePortableCopy(): Promise<void> {
  const copy = await commands.portableCopy().catch((error) => {
    console.error(
      "[startup] failed to read whether this copy is portable",
      error,
    );
    return null;
  });
  dataFolder = copy?.dataFolder ?? null;
}

/**
 * The folder a portable copy on Windows keeps everything in; null in an
 * installed one. A portable copy changes nothing on the computer: no start at
 * login, links, installed command-line tool or installer updates.
 */
export function portableDataFolder(): string | null {
  return dataFolder;
}
