import { useQuery } from "@tanstack/react-query";

import { liveQueryClient } from "~/db";

/** How many notes have a recorded transcript, counted up to `cap`. */
export function useRecordedMeetingCount(cap: number): number {
  const { data = 0 } = useQuery({
    queryKey: ["recorded_meeting_count", cap],
    staleTime: 5 * 60 * 1000,
    queryFn: async () => {
      const [row] = await liveQueryClient.execute<{ count: number }>(
        `
          SELECT COUNT(*) AS count FROM (
            SELECT session.id
            FROM sessions AS session
            WHERE session.deleted_at IS NULL
              AND EXISTS (
                SELECT 1 FROM transcripts AS transcript
                WHERE transcript.session_id = session.id
                  AND transcript.deleted_at IS NULL
              )
            LIMIT ?
          )
        `,
        [cap],
      );
      return Number(row?.count ?? 0);
    },
  });
  return data;
}
