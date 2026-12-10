import { commands } from "@anlg/plugin-session";

import { deleteSessionFiles, isSessionDeleted } from "~/session/queries";
import { useUndoDelete } from "~/store/zustand/undo-delete";

export const TRASH_QUERY_KEY = ["trash"] as const;
export const TRASH_RETENTION_DAYS = 30;
const DAY_MS = 24 * 60 * 60 * 1000;

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

export async function listTrashedSessions() {
  return unwrap(await commands.listTrashedSessions());
}

export async function restoreTrashedSession(sessionId: string) {
  useUndoDelete.getState().clearDeletion(sessionId);
  return unwrap(
    await commands.restoreTrashedSession({ session_id: sessionId }),
  );
}

/**
 * Deletes a note in the Trash for good: its files first, then its rows. A
 * note restored since the list loaded keeps its files.
 */
export async function deleteTrashedSessionForever(sessionId: string) {
  useUndoDelete.getState().clearDeletion(sessionId);
  if (!(await isSessionDeleted(sessionId))) return;
  await deleteSessionFiles(sessionId);
  unwrap(await commands.purgeTrashedSession({ session_id: sessionId }));
}

export async function emptyTrash() {
  const sessions = await listTrashedSessions();
  for (const session of sessions) {
    await deleteTrashedSessionForever(session.id);
  }
}

/** Deletes the notes that have been in the Trash for more than 30 days. */
export async function purgeExpiredTrash() {
  const expired = unwrap(await commands.listExpiredTrashedSessions());
  for (const sessionId of expired) {
    try {
      await deleteTrashedSessionForever(sessionId);
    } catch (error) {
      console.error("[trash] failed to purge an expired note", {
        sessionId,
        error,
      });
    }
  }
  return expired.length;
}

export function trashDaysLeft(deletedAt: string, now = Date.now()): number {
  const deleted = Date.parse(deletedAt);
  if (Number.isNaN(deleted)) return TRASH_RETENTION_DAYS;
  const left = deleted + TRASH_RETENTION_DAYS * DAY_MS - now;
  return Math.max(0, Math.ceil(left / DAY_MS));
}
