import { t } from "@lingui/core/macro";

import { commands as files } from "@anlg/plugin-fs-sync";
import { commands, type FileKind, type Space } from "@anlg/plugin-server";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { serverRequest, unwrap } from "./api";
import { mimeOf, WRITES } from "./upload";

import { liveQueryClient } from "~/db";
import { isSessionAudioIdle } from "~/services/audio-retention";
import { loadTeams } from "~/spaces/queries";

const EVERY_MS = 5 * 60 * 1000;
const RECENT_DAYS = 30;

/**
 * Finished meetings of the last days that belong to a space, without the
 * sensitive ones: a team's by its id, the personal ones with null. A team's
 * note that still waits on this computer is left for later, and a colleague's
 * (a `member-…` owner) is sent by the colleague.
 */
async function recentMeetings(teamSpaceId: string | null): Promise<string[]> {
  const rows = await liveQueryClient.execute<{ id: string }>(
    `
      SELECT session.id
      FROM sessions AS session
      LEFT JOIN session_spaces AS home ON home.session_id = session.id
      WHERE session.deleted_at IS NULL
        AND session.sensitive = 0
        AND session.created_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-${RECENT_DAYS} days')
        AND home.space_id IS ?
        AND COALESCE(home.held, 0) = 0
        AND session.owner_user_id NOT LIKE 'member-%'
      ORDER BY session.created_at DESC
    `,
    [teamSpaceId],
  );
  return rows.map((row) => row.id).filter(isSessionAudioIdle);
}

/**
 * Sends the recordings and attachments of recent meetings to the space each
 * one belongs to, when that space asks for them. A file goes once, even if
 * the server deletes it later. One space failing keeps none from the others.
 */
export async function sendMeetingFiles(): Promise<void> {
  const connections = (await unwrap(commands.connections())) ?? [];
  const personal = connections.flatMap(({ id, spaceId, encrypted }) =>
    spaceId && !encrypted ? [{ id, spaceId, team: null }] : [],
  );
  const teams = (await loadTeams())
    .filter((team) => WRITES.includes(team.role))
    .map((team) => ({
      id: team.connectionId,
      spaceId: team.spaceId,
      team: team.spaceId,
    }));
  let failure: unknown = null;
  for (const target of [...personal, ...teams]) {
    try {
      await sendSpaceFiles(target);
    } catch (error) {
      failure = error;
    }
  }
  if (failure) throw failure;
}

async function sendSpaceFiles({
  id: connectionId,
  spaceId,
  team,
}: {
  id: string;
  spaceId: string;
  team: string | null;
}) {
  const space = await serverRequest<Space>(
    connectionId,
    "GET",
    `/v1/spaces/${spaceId}`,
  );
  if (space.encrypted) return;
  if (!space.uploadRecordings && !space.uploadAttachments) return;
  const send = (kind: FileKind, path: string, sessionId: string) =>
    unwrap(
      commands.uploadOnce(
        connectionId,
        path,
        kind,
        mimeOf(path),
        spaceId,
        sessionId,
      ),
    );
  for (const id of await recentMeetings(team)) {
    if (space.uploadRecordings) {
      const exists = await files.audioExist(id);
      if (exists.status === "ok" && exists.data)
        await send("audio", await unwrap(files.audioPath(id)), id);
    }
    if (space.uploadAttachments) {
      const attachments = await files.attachmentList(id);
      if (attachments.status === "error") continue;
      for (const { path } of attachments.data)
        await send("attachment", path, id);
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
