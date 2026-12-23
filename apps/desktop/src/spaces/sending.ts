import { commands } from "@anlg/plugin-server";

import { liveQueryClient } from "~/db";
import { isSessionAudioIdle } from "~/services/audio-retention";
import { unwrap } from "~/settings/servers/api";

/** How long a company's note rests after its last change before it goes. */
export const REST_MINUTES = 3;

/** The company notes that wait here and were left alone long enough to go. */
async function restedNotes(): Promise<string[]> {
  const rows = await liveQueryClient.execute<{ session_id: string }>(
    `
      SELECT home.session_id
      FROM session_spaces AS home
      JOIN team_spaces AS team ON team.space_id = home.space_id
      JOIN sessions AS session
        ON session.id = home.session_id AND session.deleted_at IS NULL
      WHERE home.held = 1
        AND max(
          home.created_at,
          session.updated_at,
          COALESCE((
            SELECT MAX(updated_at) FROM session_documents WHERE session_id = home.session_id
          ), ''),
          COALESCE((
            SELECT MAX(updated_at) FROM transcripts WHERE session_id = home.session_id
          ), '')
        ) < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-${REST_MINUTES} minutes')
    `,
  );
  return rows.map((row) => row.session_id);
}

/** Lets go of the notes nobody is recording, transcribing or writing. */
export async function releaseRestedNotes(): Promise<void> {
  for (const sessionId of await restedNotes()) {
    if (!isSessionAudioIdle(sessionId)) continue;
    await unwrap(commands.holdNote(sessionId, false));
  }
}

/** Sends a company's note now instead of when it has rested. */
export async function sendNoteNow(
  sessionId: string,
  connectionId: string,
): Promise<void> {
  await unwrap(commands.holdNote(sessionId, false));
  await unwrap(commands.syncNow(connectionId));
}
