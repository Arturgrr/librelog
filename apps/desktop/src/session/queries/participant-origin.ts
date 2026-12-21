import { useLiveQuery } from "~/db";

/**
 * How a person took part in a meeting, as far as the note can tell: they
 * spoke (a transcript speaker is theirs), they were only mentioned (their
 * name comes up in the transcript), or they were on the list and neither.
 */
export type ParticipantOrigin = "spoke" | "mentioned" | "invited";

type OriginSqlRow = {
  human_id: string;
  name: string;
  spoke: number;
};

type TranscriptTextSqlRow = { text: string | null };

/**
 * Words of a name long enough to look for: a first name like "Al" would
 * match too much ordinary text.
 */
function nameParts(name: string): string[] {
  return name
    .normalize("NFC")
    .toLocaleLowerCase()
    .split(/\s+/)
    .filter((part) => part.length >= 3);
}

function mentions(text: string, name: string): boolean {
  const parts = nameParts(name);
  if (parts.length === 0) return false;
  const words = new Set(
    text
      .normalize("NFC")
      .toLocaleLowerCase()
      .split(/[^\p{L}\p{N}-]+/u),
  );
  // The full name, or its first word as people usually say it.
  return parts.every((part) => words.has(part)) || words.has(parts[0]);
}

export function participantOrigins(
  participants: { humanId: string; name: string; spoke: boolean }[],
  transcriptText: string,
): Record<string, ParticipantOrigin> {
  const origins: Record<string, ParticipantOrigin> = {};
  for (const participant of participants) {
    origins[participant.humanId] = participant.spoke
      ? "spoke"
      : mentions(transcriptText, participant.name)
        ? "mentioned"
        : "invited";
  }
  return origins;
}

const EMPTY_ORIGINS: Record<string, ParticipantOrigin> = {};

/**
 * Origins of the meeting's people other than you, once the meeting has a
 * transcript; before that, nothing can be told apart.
 */
export function useParticipantOrigins(
  sessionId: string,
): Record<string, ParticipantOrigin> {
  const { data: rows } = useLiveQuery<OriginSqlRow, OriginSqlRow[]>({
    sql: `
      SELECT
        participant.human_id,
        COALESCE(NULLIF(human.name, ''), participant.display_name) AS name,
        EXISTS (
          SELECT 1
          FROM transcripts AS transcript, json_each(transcript.speaker_hints_json) AS hint
          WHERE transcript.session_id = participant.session_id
            AND json_extract(hint.value, '$.type')
              IN ('user_speaker_assignment', 'automatic_speaker_assignment')
            AND COALESCE(
              json_extract(hint.value, '$.value.human_id'),
              CASE WHEN json_valid(json_extract(hint.value, '$.value'))
                THEN json_extract(json_extract(hint.value, '$.value'), '$.human_id')
              END
            ) = participant.human_id
        ) AS spoke
      FROM session_participants AS participant
      JOIN sessions AS session ON session.id = participant.session_id
      LEFT JOIN humans AS human
        ON human.id = participant.human_id AND human.deleted_at IS NULL
      WHERE participant.session_id = ?
        AND participant.deleted_at IS NULL
        AND participant.source <> 'excluded'
        AND participant.human_id <> ''
        AND participant.human_id <> COALESCE(session.owner_user_id, '')
    `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows,
  });
  const { data: text } = useLiveQuery<TranscriptTextSqlRow, string>({
    sql: `
      SELECT group_concat(json_extract(word.value, '$.text'), ' ') AS text
      FROM transcripts AS transcript, json_each(transcript.words_json) AS word
      WHERE transcript.session_id = ?
    `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows[0]?.text ?? "",
  });

  if (!rows || !text) return EMPTY_ORIGINS;
  return participantOrigins(
    rows.map((row) => ({
      humanId: row.human_id,
      name: row.name,
      spoke: Boolean(row.spoke),
    })),
    text,
  );
}
