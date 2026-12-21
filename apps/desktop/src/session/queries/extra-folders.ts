import { executeTransaction, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";

const EMPTY_EXTRA_FOLDERS: string[] = [];

/**
 * Folders a note is also filed in, besides its main folder. The main folder
 * keeps the recording on disk; extra folders only list the note.
 */
export function useSessionExtraFolders(sessionId: string): string[] {
  const { data = EMPTY_EXTRA_FOLDERS } = useLiveQuery<
    { folder_path: string },
    string[]
  >({
    sql: `
      SELECT folder_path
      FROM session_extra_folders
      WHERE session_id = ?
      ORDER BY folder_path
    `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows.map((row) => row.folder_path),
  });
  return sessionId ? data : EMPTY_EXTRA_FOLDERS;
}

/** Files the note in `folderPath` too, or takes it out of that folder. */
export function setSessionExtraFolder(
  sessionId: string,
  folderPath: string,
  included: boolean,
): Promise<void> {
  return enqueueDatabaseWrite(`session:${sessionId}`, async () => {
    await executeTransaction([
      included
        ? {
            // The main folder is never listed again as an extra one.
            sql: `
              INSERT OR IGNORE INTO session_extra_folders (session_id, folder_path)
              SELECT id, ? FROM sessions
              WHERE id = ? AND deleted_at IS NULL AND folder_path <> ?
            `,
            params: [folderPath, sessionId, folderPath],
          }
        : {
            sql: `DELETE FROM session_extra_folders WHERE session_id = ? AND folder_path = ?`,
            params: [sessionId, folderPath],
          },
    ]);
  });
}
