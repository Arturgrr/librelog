import type { DisclosureAttempt, ParticipantConsent } from "./meeting-consent";

import { executeTransaction, liveQueryClient } from "~/db";

// Restarting the app or resuming a stopped recording must not post the notice
// into the same meeting's chat again.
export async function hasSentDisclosure(sessionId: string): Promise<boolean> {
  const rows = await liveQueryClient.execute<{ found: number }>(
    `
      SELECT 1 AS found FROM session_disclosure_attempts
      WHERE session_id = ? AND delivery = 'sent'
      LIMIT 1
    `,
    [sessionId],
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
