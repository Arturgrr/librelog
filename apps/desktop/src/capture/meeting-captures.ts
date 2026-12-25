import { t } from "@lingui/core/macro";

import { commands as annotate, type Listed } from "@anlg/plugin-annotate";
import {
  commands as capture,
  type CaptureEntry,
  type CaptureKind,
} from "@anlg/plugin-capture";
import { commands as fsSync } from "@anlg/plugin-fs-sync";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { catalogLocalNoteAttachment } from "~/session/attachments";

/**
 * A capture the person attached to a meeting from its card. Its files are
 * copies in the meeting's own folder, so they outlive the capture, the
 * annotation's retention and later changes to either. Agents read it too:
 * `crates/agent-access/src/captures.rs`.
 */
export type MeetingCapture = {
  /** The document's id. */
  id: string;
  /** The capture's or the annotation's id. */
  captureId: string;
  kind: CaptureKind | "annotation";
  /** The picture or movie; an annotation's contact sheet. */
  attachmentId: string;
  /** A still of a movie or GIF. */
  thumbnailId: string | null;
  /** When it was taken, or its recording started. */
  capturedAt: string;
  durationMs: number;
  width: number;
  height: number;
  /** Only an annotation has the rest. */
  narration: string | null;
  summary: string | null;
  videoId: string | null;
  frameIds: string[];
};

type Files = { main: string } & Partial<
  Record<"thumbnail" | "video", string | null>
> & { frames?: string[] };

type Attachable = {
  captureId: string;
  files: Files;
  /** What its files are named after, when not after themselves. */
  stem?: string;
} & Pick<
  MeetingCapture,
  | "kind"
  | "capturedAt"
  | "durationMs"
  | "width"
  | "height"
  | "narration"
  | "summary"
>;

const CONTENT_TYPES: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  mp4: "video/mp4",
  mov: "video/quicktime",
  webm: "video/webm",
};

const basename = (path: string) => path.split(/[\\/]/u).pop() ?? path;

export function meetingCaptureId(meeting: string, captureId: string) {
  return `${meeting}:meeting-capture:${captureId}`;
}

export function captureAttachable(entry: CaptureEntry): Attachable {
  return {
    captureId: entry.id,
    kind: entry.kind,
    files: {
      main: entry.path,
      thumbnail: entry.kind === "screenshot" ? null : entry.thumbnailPath,
    },
    capturedAt: new Date(entry.createdMs).toISOString(),
    durationMs: entry.durationMs,
    width: entry.width,
    height: entry.height,
    narration: null,
    summary: null,
  };
}

export function annotationAttachable(annotation: Listed): Attachable {
  return {
    captureId: annotation.id,
    kind: "annotation",
    files: {
      main: annotation.contactSheet,
      video: annotation.video,
      frames: annotation.frames,
    },
    stem: annotation.id,
    capturedAt: new Date(annotation.createdAtMs).toISOString(),
    durationMs: annotation.durationMs,
    width: 0,
    height: 0,
    narration: annotation.narration.trim() || null,
    summary: withoutPaths(annotation) || null,
  };
}

/** The summary without the bundle's folder and files, which retention removes. */
function withoutPaths({ summary, dir }: Listed) {
  return summary
    .replace(` · ${dir}]`, "]")
    .split("\n")
    .filter((line) => !/^(Open contact-sheet\.png| +⌕ )/u.test(line))
    .join("\n")
    .trim();
}

/**
 * Copies a capture into the meeting's folder and lists it in its note.
 * Attached again, such as after an edit, the new copy takes the old one's
 * place.
 */
export async function attachToMeeting(
  meeting: string,
  item: Attachable,
  { onlyIfListed = false }: { onlyIfListed?: boolean } = {},
): Promise<void> {
  const [note] = await liveQueryClient.execute<{ id: string }>(
    `SELECT id FROM sessions WHERE id = ? AND deleted_at IS NULL`,
    [meeting],
  );
  if (!note) throw new Error(noteGone());
  const id = meetingCaptureId(meeting, item.captureId);
  const [before] = await loadMeetingCaptures(meeting, id);
  const copied: string[] = [];
  const copy = async (path: string, named?: string) => {
    const result = await fsSync.attachmentCopy(
      meeting,
      path,
      named ?? (item.stem ? `${item.stem}-${basename(path)}` : basename(path)),
    );
    if (result.status === "error") throw new Error(result.error);
    const { attachmentId, sizeBytes, sha256 } = result.data;
    copied.push(attachmentId);
    await catalogLocalNoteAttachment({
      sessionId: meeting,
      attachmentId,
      filename: attachmentId,
      contentType:
        CONTENT_TYPES[attachmentId.split(".").pop()?.toLowerCase() ?? ""] ??
        "application/octet-stream",
      sizeBytes,
      sha256,
    });
    return attachmentId;
  };

  try {
    const { main, thumbnail, video, frames = [] } = item.files;
    const attachmentId = await copy(main);
    const record: MeetingCapture = {
      id,
      captureId: item.captureId,
      kind: item.kind,
      attachmentId,
      thumbnailId: thumbnail
        ? await copy(
            thumbnail,
            `${attachmentId.replace(/\.[^.]+$/u, "")}-thumbnail.png`,
          )
        : null,
      capturedAt: item.capturedAt,
      durationMs: item.durationMs,
      width: item.width,
      height: item.height,
      narration: item.narration,
      summary: item.summary,
      videoId: video ? await copy(video) : null,
      frameIds: [],
    };
    for (const frame of frames) record.frameIds.push(await copy(frame));
    if (!(await save(meeting, record, onlyIfListed))) {
      if (!onlyIfListed) throw new Error(noteGone());
      // Removed from the meeting meanwhile.
      await removeFiles(meeting, copied);
      return;
    }
  } catch (error) {
    await removeFiles(meeting, copied);
    throw error;
  }
  if (before) await removeFiles(meeting, filesOf(before));
}

const noteGone = () => t`The meeting's note no longer exists.`;

/** Whether it was written: not into a note that is gone. */
async function save(
  meeting: string,
  record: MeetingCapture,
  onlyIfListed: boolean,
): Promise<boolean> {
  const now = new Date().toISOString();
  const [written] = await enqueueDatabaseWrite(`session:${meeting}`, () =>
    executeTransaction([
      {
        sql: `
          INSERT INTO session_documents (
            id, session_id, kind, title, body_format, body, source_hash,
            generation_metadata_json, sort_order, created_by, updated_by,
            created_at, updated_at, deleted_at
          )
          SELECT
            ?, id, 'meeting_capture', ?, 'json', ?, ?, ?, ?, owner_user_id,
            owner_user_id, ?, ?, NULL
          FROM sessions
          WHERE id = ? AND deleted_at IS NULL
            AND (? = 0 OR EXISTS (
              SELECT 1 FROM session_documents
              WHERE id = ? AND deleted_at IS NULL
            ))
          ON CONFLICT(id) DO UPDATE SET
            body = excluded.body,
            source_hash = excluded.source_hash,
            updated_at = excluded.updated_at,
            deleted_at = NULL
        `,
        params: [
          record.id,
          meetingCaptureLabel(record.kind),
          JSON.stringify(record),
          record.attachmentId,
          JSON.stringify({ source: "meeting_capture", version: 1 }),
          new Date(record.capturedAt).getTime(),
          now,
          now,
          meeting,
          onlyIfListed ? 1 : 0,
          record.id,
        ],
      },
    ]),
  );
  return Boolean(written);
}

export async function removeMeetingCapture(
  meeting: string,
  record: MeetingCapture,
): Promise<void> {
  const now = new Date().toISOString();
  await enqueueDatabaseWrite(`session:${meeting}`, () =>
    executeTransaction([
      {
        sql: `UPDATE session_documents SET deleted_at = ?, updated_at = ?
              WHERE id = ? AND kind = 'meeting_capture'`,
        params: [now, now, record.id],
      },
    ]),
  );
  await removeFiles(meeting, filesOf(record));
  // Its card, if still up, can attach it again.
  const told = await capture.cardAttached(record.captureId, false);
  if (told.status === "error") console.error("[capture] card", told.error);
}

function filesOf(record: MeetingCapture) {
  return [
    record.attachmentId,
    record.thumbnailId,
    record.videoId,
    ...record.frameIds,
  ].filter((id): id is string => Boolean(id));
}

/** Copies nothing lists any more; one left behind only takes space. */
async function removeFiles(meeting: string, attachmentIds: string[]) {
  if (attachmentIds.length === 0) return;
  try {
    const now = new Date().toISOString();
    await enqueueDatabaseWrite(`session:${meeting}`, () =>
      executeTransaction(
        attachmentIds.map((attachmentId) => ({
          sql: `UPDATE session_attachments SET deleted_at = ?, updated_at = ?
                WHERE session_id = ? AND relative_path = ? AND deleted_at IS NULL`,
          params: [now, now, meeting, `attachments/${attachmentId}`],
        })),
      ),
    );
    for (const attachmentId of attachmentIds) {
      const removed = await fsSync.attachmentRemove(meeting, attachmentId);
      if (removed.status === "error") throw new Error(removed.error);
    }
  } catch (error) {
    console.error("[capture] meeting copy", error);
  }
}

/** An edited capture is copied again into the meetings that have it. */
export async function refreshMeetingCaptures(captureId: string): Promise<void> {
  const rows = await liveQueryClient.execute<{ session_id: string }>(
    `SELECT session_id FROM session_documents
     WHERE kind = 'meeting_capture' AND deleted_at IS NULL
       AND id = session_id || ':meeting-capture:' || ?`,
    [captureId],
  );
  if (rows.length === 0) return;
  const captures = await capture.listCaptures();
  if (captures.status === "error") throw new Error(captures.error);
  const entry = captures.data.find((candidate) => candidate.id === captureId);
  if (!entry) return;
  for (const row of rows) {
    await attachToMeeting(row.session_id, captureAttachable(entry), {
      onlyIfListed: true,
    });
  }
}

export async function findAnnotation(id: string): Promise<Listed> {
  const listed = await annotate.list();
  if (listed.status === "error") throw new Error(listed.error);
  const found = listed.data.find((annotation) => annotation.id === id);
  if (!found) throw new Error(t`The annotation no longer exists.`);
  return found;
}

export function meetingCaptureLabel(kind: MeetingCapture["kind"]) {
  switch (kind) {
    case "screenshot":
      return t`Screenshot`;
    case "video":
      return t`Video`;
    case "gif":
      return "GIF";
    case "annotation":
      return t`Annotation`;
  }
}

type Row = { id: string; body: string };

const MEETING_CAPTURES_SQL = `
  SELECT id, body
  FROM session_documents
  WHERE session_id = ?
    AND (? = '' OR id = ?)
    AND kind = 'meeting_capture'
    AND deleted_at IS NULL
  ORDER BY sort_order ASC, created_at ASC
`;

export async function loadMeetingCaptures(
  meeting: string,
  id = "",
): Promise<MeetingCapture[]> {
  const rows = await liveQueryClient.execute<Row>(MEETING_CAPTURES_SQL, [
    meeting,
    id,
    id,
  ]);
  return rows.flatMap(parseMeetingCapture);
}

const NONE: MeetingCapture[] = [];

export function useMeetingCaptures(meeting: string): MeetingCapture[] {
  const { data = NONE } = useLiveQuery<Row, MeetingCapture[]>({
    sql: MEETING_CAPTURES_SQL,
    params: [meeting, "", ""],
    enabled: Boolean(meeting),
    mapRows: (rows) => rows.flatMap(parseMeetingCapture),
  });
  return meeting ? data : NONE;
}

function parseMeetingCapture(row: Row): MeetingCapture[] {
  try {
    const value = JSON.parse(row.body) as MeetingCapture;
    return typeof value.attachmentId === "string" &&
      !Number.isNaN(new Date(value.capturedAt).getTime())
      ? [{ ...value, id: row.id, frameIds: value.frameIds ?? [] }]
      : [];
  } catch {
    return [];
  }
}

/** What the chat about a note reads of its captures. */
export function formatMeetingCaptures(records: MeetingCapture[]) {
  return records
    .map((record) => {
      const time = new Date(record.capturedAt).toLocaleTimeString([], {
        hour: "2-digit",
        minute: "2-digit",
      });
      const what = `- ${time}: ${record.kind} (${record.attachmentId})`;
      const said = record.summary ?? record.narration;
      return said ? `${what}\n${said.replace(/^/gmu, "  ")}` : what;
    })
    .join("\n");
}
