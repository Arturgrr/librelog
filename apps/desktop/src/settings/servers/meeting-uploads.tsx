import { t } from "@lingui/core/macro";

import { commands as files } from "@anlg/plugin-fs-sync";
import { commands, type Space } from "@anlg/plugin-server";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { serverRequest, unwrap } from "./api";
import { mimeOf } from "./upload";

import { liveQueryClient } from "~/db";
import { isSessionAudioIdle } from "~/services/audio-retention";

const EVERY_MS = 5 * 60 * 1000;
const RECENT_DAYS = 30;

/** Finished meetings of the last days, without the sensitive ones. */
async function recentMeetings(): Promise<string[]> {
  const rows = await liveQueryClient.execute<{ id: string }>(
    `
      SELECT id
      FROM sessions
      WHERE deleted_at IS NULL
        AND sensitive = 0
        AND created_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-${RECENT_DAYS} days')
      ORDER BY created_at DESC
    `,
  );
  return rows.map((row) => row.id).filter(isSessionAudioIdle);
}

/**
 * Sends the recordings and attachments of recent meetings to the space the
 * library syncs with, when that space asks for them. A file goes once, even
 * if the server deletes it later.
 */
export async function sendMeetingFiles(): Promise<void> {
  const connections = (await unwrap(commands.connections())) ?? [];
  for (const connection of connections) {
    if (!connection.spaceId || connection.encrypted) continue;
    const space = await serverRequest<Space>(
      connection.id,
      "GET",
      `/v1/spaces/${connection.spaceId}`,
    );
    if (space.encrypted) continue;
    if (!space.uploadRecordings && !space.uploadAttachments) continue;
    for (const id of await recentMeetings()) {
      if (space.uploadRecordings) {
        const exists = await files.audioExist(id);
        if (exists.status === "ok" && exists.data) {
          const path = await unwrap(files.audioPath(id));
          await unwrap(
            commands.uploadOnce(
              connection.id,
              path,
              "audio",
              mimeOf(path),
              space.id,
              id,
            ),
          );
        }
      }
      if (space.uploadAttachments) {
        const attachments = await files.attachmentList(id);
        if (attachments.status === "error") continue;
        for (const { path } of attachments.data) {
          await unwrap(
            commands.uploadOnce(
              connection.id,
              path,
              "attachment",
              mimeOf(path),
              space.id,
              id,
            ),
          );
        }
      }
    }
  }
}

export function MeetingUploads() {
  useMountEffect(() => {
    let running = false;
    let told = "";
    const send = async () => {
      if (running) return;
      running = true;
      try {
        await sendMeetingFiles();
        told = "";
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        console.error("[servers] meeting files", message);
        // Out of space or away: said once, tried again quietly.
        if (message !== told)
          toast.warning(t`Meeting files could not be sent to your server.`, {
            description: message,
          });
        told = message;
      } finally {
        running = false;
      }
    };
    void send();
    const timer = setInterval(() => void send(), EVERY_MS);
    return () => clearInterval(timer);
  });
  return null;
}
