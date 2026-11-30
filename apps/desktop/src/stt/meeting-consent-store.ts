import type { DisclosureAttempt, ParticipantConsent } from "./meeting-consent";

import { executeTransaction, liveQueryClient } from "~/db";

// How long a sent notice covers later recordings of the same note: as Anarlog
// keeps its claim on a session's notice, a week.
export const DISCLOSURE_COVERS_MS = 7 * 24 * 60 * 60 * 1000;

// Restarting the app or resuming a stopped recording must not post the notice
// into the same meeting's chat again, but a note picked up again in a call
// days later is another meeting, whose chat never saw it.
export async function hasSentDisclosure(
  sessionId: string,
  now = Date.now(),
): Promise<boolean> {
  const rows = await liveQueryClient.execute<{ found: number }>(
    `
      SELECT 1 AS found FROM session_disclosure_attempts
      WHERE session_id = ? AND delivery = 'sent' AND attempted_at >= ?
      LIMIT 1
    `,
    [sessionId, new Date(now - DISCLOSURE_COVERS_MS).toISOString()],
  );
  return rows.length > 0;
}

export async function persistDisclosureAttempt(
  attempt: DisclosureAttempt,
): Promise<void> {
  await executeTransaction([
    {
      sql: `
        INSERT INTO session_disclosure_attempts (
          id, session_id, attempted_at, platform, surface,
          message_version, message, delivery, failure_reason
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
      `,
      params: [
        attempt.id,
        attempt.sessionId,
        attempt.attemptedAt,
        attempt.platform,
        attempt.surface,
        attempt.messageVersion,
        attempt.message,
        attempt.delivery,
        attempt.failureReason,
      ],
    },
  ]);
}

export async function persistParticipantConsent(
  consent: ParticipantConsent,
): Promise<void> {
  await executeTransaction([
    {
      sql: `
        INSERT INTO session_participant_consent (
          session_id, participant_key, status, source, updated_at
        ) VALUES (?, ?, ?, ?, ?)
        ON CONFLICT(session_id, participant_key) DO UPDATE SET
          status = excluded.status,
          source = excluded.source,
          updated_at = excluded.updated_at
      `,
      params: [
        consent.sessionId,
        consent.participantKey,
        consent.status,
        consent.source,
        consent.updatedAt,
      ],
    },
  ]);
}
