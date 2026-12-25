import { useLiveQuery } from "~/db";
import { getEligibility } from "~/services/enhancer/eligibility";
import { useListener } from "~/stt/contexts";

// A transcript with this many words is always long enough to summarize, so
// its words are not read.
const MANY_WORDS = 200;

/** Whether a finished meeting has words, but too few for the automatic summary. */
export function useIsShortMeeting(sessionId: string): boolean {
  const finished = useListener(
    (state) => state.getSessionMode(sessionId) === "inactive",
  );
  const { data = false } = useLiveQuery<{ words_json: string | null }, boolean>(
    {
      sql: `
      SELECT CASE
        WHEN NOT json_valid(words_json) THEN '[]'
        WHEN json_array_length(words_json) < ${MANY_WORDS} THEN words_json
      END AS words_json
      FROM transcripts
      WHERE session_id = ? AND deleted_at IS NULL
    `,
      params: [sessionId],
      enabled: Boolean(sessionId) && finished,
      mapRows: (rows) => {
        if (rows.some((row) => row.words_json === null)) return false;
        const eligibility = getEligibility(
          rows.map((row) => ({
            words: JSON.parse(row.words_json ?? "[]") as { text?: unknown }[],
          })),
        );
        return (
          !eligibility.eligible &&
          eligibility.code === "transcript_too_short" &&
          eligibility.wordCount > 0
        );
      },
    },
  );
  return finished && data;
}
