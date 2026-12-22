import { t } from "@lingui/core/macro";
import { create } from "zustand";

import { commands as files } from "@anlg/plugin-fs-sync";
import { commands, type FileInfo } from "@anlg/plugin-server";

import { isInFolder, loadNoteSpace, loadTeams, type Team } from "./queries";

import { liveQueryClient } from "~/db";
import { serverRequest, unwrap } from "~/settings/servers/api";
import { WRITES } from "~/settings/servers/upload";

type SpaceDialog =
  | { kind: "move"; sessionId: string; team: Team; folder: string }
  | { kind: "copy"; sessionId: string; team: Team | null };

/** The question to answer before a note changes hands. */
export const useSpaceDialog = create<{
  dialog: SpaceDialog | null;
  ask: (dialog: SpaceDialog) => void;
  close: () => void;
}>((set) => ({
  dialog: null,
  ask: (dialog) => set({ dialog }),
  close: () => set({ dialog: null }),
}));

export const canWrite = (team: Team) => WRITES.includes(team.role);

/** What a note takes along when it becomes a company's. */
export type NoteContents = {
  title: string;
  hasAudio: boolean;
  tasks: number;
  attachments: number;
  participants: number;
};

export async function loadNoteContents(
  sessionId: string,
): Promise<NoteContents> {
  const [rows, audio, attachments] = await Promise.all([
    liveQueryClient.execute<{
      title: string;
      tasks: number;
      participants: number;
    }>(
      `
        SELECT title,
          (SELECT COUNT(*) FROM action_items
            WHERE session_id = session.id AND deleted_at IS NULL) AS tasks,
          (SELECT COUNT(*) FROM session_participants
            WHERE session_id = session.id AND deleted_at IS NULL
              AND source <> 'excluded') AS participants
        FROM sessions AS session
        WHERE id = ? AND deleted_at IS NULL
      `,
      [sessionId],
    ),
    files.audioExist(sessionId),
    files.attachmentList(sessionId),
  ]);
  const row = rows[0];
  if (!row) throw new Error(t`This note could not be read.`);
  return {
    title: row.title,
    hasAudio: audio.status === "ok" && audio.data,
    tasks: Number(row.tasks),
    attachments: attachments.status === "ok" ? attachments.data.length : 0,
    participants: Number(row.participants),
  };
}

/** Gives a personal note to a company, into a folder of the company's. */
export async function moveToTeam(
  sessionId: string,
  team: Team,
  folder = team.rootFolder,
): Promise<void> {
  const inside = isInFolder(folder, team.rootFolder)
    ? folder.slice(team.rootFolder.length + 1)
    : "";
  await unwrap(commands.giveNote(sessionId, team.spaceId, inside));
}

/** Makes a company's note personal again; refused once the company has it. */
export async function backToPersonal(sessionId: string): Promise<void> {
  if (!(await unwrap(commands.takeBackNote(sessionId))))
    throw new Error(
      t`This note was already sent. You can copy it to your personal notes instead.`,
    );
}

/** Copies a company's note, with its files, and returns the personal copy. */
export async function copyToPersonal(sessionId: string): Promise<{
  id: string;
  filesFailed: boolean;
}> {
  const id = await unwrap(commands.copyNote(sessionId));
  let filesFailed = false;
  try {
    if (await unwrap(files.audioExist(sessionId)))
      await unwrap(
        files.audioImport(id, await unwrap(files.audioPath(sessionId))),
      );
    for (const { path } of await unwrap(files.attachmentList(sessionId)))
      await unwrap(files.attachmentImport(id, path, fileName(path)));
  } catch (error) {
    console.error("[spaces] files of the copy", error);
    filesFailed = true;
  }
  return { id, filesFailed };
}

const fileName = (path: string) => path.split(/[/\\]/).pop() ?? path;

/** The files a company has of a note that are not on this computer. */
export async function missingFiles(
  sessionId: string,
  team: Team,
): Promise<FileInfo[]> {
  const [remote, hasAudio, attachments] = await Promise.all([
    serverRequest<FileInfo[]>(
      team.connectionId,
      "GET",
      `/v1/files?space_id=${encodeURIComponent(team.spaceId)}&parent_id=${encodeURIComponent(sessionId)}`,
    ),
    unwrap(files.audioExist(sessionId)),
    unwrap(files.attachmentList(sessionId)),
  ]);
  const here = new Set(attachments.map(({ path }) => fileName(path)));
  return remote.filter(({ status, kind, name }) => {
    if (status !== "ready") return false;
    return kind === "audio"
      ? !hasAudio
      : kind === "attachment" && !here.has(name);
  });
}

export async function downloadMissingFiles(
  sessionId: string,
  team: Team,
): Promise<void> {
  const missing = await missingFiles(sessionId, team);
  for (const file of missing) {
    const path = await unwrap(
      commands.downloadFile(team.connectionId, file.id),
    );
    if (file.kind === "audio") await unwrap(files.audioImport(sessionId, path));
    else
      await unwrap(
        files.attachmentImport(sessionId, path, fileName(file.name)),
      );
  }
}

/** Stops keeping a company's notes here, and deletes them when asked to. */
export async function leaveTeam(
  spaceId: string,
  removeNotes: boolean,
): Promise<void> {
  const removed = await unwrap(commands.leaveTeam(spaceId, removeNotes));
  for (const id of removed) {
    const deleted = await files.deleteSessionFolder(id);
    if (deleted.status === "error")
      console.error("[spaces] files of a removed note", deleted.error);
  }
}

/**
 * Whether filing a note in `folder` would change whose it is. A folder alone
 * never does that: this opens the question that says what it means instead.
 */
export async function crossesSpaces(
  sessionId: string,
  folder: string,
): Promise<boolean> {
  const [space, teams] = await Promise.all([
    loadNoteSpace(sessionId),
    loadTeams(),
  ]);
  const team = teams.find((team) => isInFolder(folder, team.rootFolder));
  // Outside its company's folders, a note only leaves when it is copied, and
  // one of a company that is gone from here may be in any of the others.
  if (team ? team.spaceId === space.spaceId : !space.team || !folder)
    return false;
  if (team && !space.spaceId)
    useSpaceDialog.getState().ask({ kind: "move", sessionId, team, folder });
  else
    useSpaceDialog
      .getState()
      .ask({ kind: "copy", sessionId, team: space.team });
  return true;
}
