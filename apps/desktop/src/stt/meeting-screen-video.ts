import { t } from "@lingui/core/macro";

import { commands as captureCommands } from "@anlg/plugin-capture";
import { commands as fsSyncCommands } from "@anlg/plugin-fs-sync";
import { toast } from "@anlg/ui/components/ui/toast";

import { recordingQuality } from "~/capture/flow";
import { executeTransaction } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { catalogLocalNoteAttachment } from "~/session/attachments";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";

/** Long enough for any meeting; Capture's own recordings stop at 30 min. */
const MAX_MEETING_VIDEO_S = 6 * 60 * 60;

export type MeetingScreenVideo = {
  attachmentId: string;
  /** When the video's first frame was recorded, to line it up with the audio. */
  startedAt: string;
  durationMs: number;
  width: number;
  height: number;
};

export function meetingScreenVideoDocumentId(sessionId: string) {
  return `${sessionId}:meeting-screen-video`;
}

/**
 * Records the whole screen, without sound, while a meeting records, when the
 * person turned it on, and attaches the movie to the note when the meeting
 * stops. Resolves to the function that stops it. Uses Capture's recorder, so
 * one already recording (the person's own) leaves the meeting without video.
 */
export async function startMeetingScreenVideo({
  sessionId,
}: {
  sessionId: string;
}): Promise<() => Promise<void>> {
  const nothing = async () => {};
  const stored = await getStoredSettingValues();
  if (!resolveConfigValue("meeting_screen_video", stored)) {
    return nothing;
  }
  const started = await captureCommands
    .startRecording({
      mode: "fullscreen",
      output: "mp4",
      fps: 30,
      ...recordingQuality({
        recordScale: resolveConfigValue("capture_record_scale", stored),
        recordMaxHeight: resolveConfigValue(
          "capture_record_max_height",
          stored,
        ),
        recordCodec: resolveConfigValue("capture_record_codec", stored),
      }),
      showCursor: true,
      microphone: false,
      systemAudio: false,
      countdownS: 0,
      camera: false,
      bar: false,
      gifFps: 15,
      gifMaxWidth: 720,
      copy: false,
      saveDir: null,
      folder: null,
      showCard: false,
      labels: {
        areaHint: null,
        windowHint: null,
        discardQuestion: null,
        discard: null,
        keep: null,
        copy: null,
        save: null,
        show: null,
        edit: null,
        close: null,
        attach: null,
        attached: null,
        bar: {},
      },
      maxDurationS: MAX_MEETING_VIDEO_S,
    })
    .catch((error: unknown) => ({
      status: "error" as const,
      error: String(error),
    }));
  if (started.status === "error" || started.data.status !== "recording") {
    if (started.status === "error") {
      toast.warning(t`The screen isn't being recorded`, {
        id: "meeting-screen-video",
        description: started.error,
      });
    }
    return nothing;
  }
  const startedAt = new Date().toISOString();

  return async () => {
    const stopped = await captureCommands.stopRecording();
    if (stopped.status === "error" || stopped.data.status !== "captured") {
      return;
    }
    try {
      await attachMeetingScreenVideo(sessionId, startedAt, stopped.data.entry);
    } catch (error) {
      console.error("[listener] failed to attach the screen video", error);
      toast.error(
        t`The meeting's screen video could not be added to the note`,
        {
          description: error instanceof Error ? error.message : String(error),
        },
      );
    }
  };
}

async function attachMeetingScreenVideo(
  sessionId: string,
  startedAt: string,
  entry: {
    id: string;
    path: string;
    durationMs: number;
    width: number;
    height: number;
  },
) {
  const filename = `screen-${startedAt.replace(/[:.]/g, "-")}.mp4`;
  const imported = await fsSyncCommands.attachmentImport(
    sessionId,
    entry.path,
    filename,
  );
  if (imported.status === "error") throw new Error(imported.error);
  // The movie moved into the note; Capture's list no longer needs it.
  await captureCommands.deleteCapture(entry.id).catch(() => undefined);

  const { attachmentId, sizeBytes, sha256 } = imported.data;
  await catalogLocalNoteAttachment({
    sessionId,
    attachmentId,
    filename,
    contentType: "video/mp4",
    sizeBytes,
    sha256,
  });
  const video: MeetingScreenVideo = {
    attachmentId,
    startedAt,
    durationMs: entry.durationMs,
    width: entry.width,
    height: entry.height,
  };
  const now = new Date().toISOString();
  await enqueueDatabaseWrite(`session:${sessionId}`, () =>
    executeTransaction([
      {
        sql: `
          INSERT INTO session_documents (
            id, session_id, kind, title, body_format, body, source_hash,
            generation_metadata_json, sort_order, created_by, updated_by,
            created_at, updated_at, deleted_at
          )
          SELECT
            ?, id, 'meeting_screen_video', ?, 'json', ?, ?, ?, 0,
            owner_user_id, owner_user_id, ?, ?, NULL
          FROM sessions
          WHERE id = ? AND deleted_at IS NULL
          ON CONFLICT(id) DO UPDATE SET
            body = excluded.body,
            source_hash = excluded.source_hash,
            updated_at = excluded.updated_at
        `,
        params: [
          meetingScreenVideoDocumentId(sessionId),
          t`Screen recording`,
          JSON.stringify(video),
          sha256,
          JSON.stringify({ source: "meeting_screen_video", version: 1 }),
          now,
          now,
          sessionId,
        ],
      },
    ]),
  );
}

export function parseMeetingScreenVideo(
  body: string,
): MeetingScreenVideo | null {
  try {
    const value = JSON.parse(body) as Partial<MeetingScreenVideo>;
    if (
      typeof value.attachmentId !== "string" ||
      typeof value.startedAt !== "string" ||
      Number.isNaN(new Date(value.startedAt).getTime())
    ) {
      return null;
    }
    return {
      attachmentId: value.attachmentId,
      startedAt: value.startedAt,
      durationMs: Number(value.durationMs) || 0,
      width: Number(value.width) || 0,
      height: Number(value.height) || 0,
    };
  } catch {
    return null;
  }
}

/**
 * Where the video should be when the meeting's audio is at `audioSeconds`:
 * the video started `offsetSeconds` after the audio did. Null before the
 * video's first frame or past its end.
 */
export function videoTimeFor(
  audioSeconds: number,
  offsetSeconds: number,
  videoDurationSeconds: number,
): number | null {
  const time = audioSeconds - offsetSeconds;
  if (time < 0) return null;
  if (videoDurationSeconds > 0 && time > videoDurationSeconds) return null;
  return time;
}
