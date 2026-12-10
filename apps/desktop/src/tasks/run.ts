import type { LanguageModel } from "ai";

import { extractActionItems, type OwnerCandidate } from "./extract";
import { saveExtractedActionItems } from "./sync";

import { liveQueryClient } from "~/db";
import type { SummarySource } from "~/session/citations/markers";
import { loadPreviousMeetingContext } from "~/session/follow-up/queries";

const latestRuns = new Map<string, symbol>();

type SessionRow = {
  owner_user_id: string;
  date: string;
  self_name: string | null;
};

/**
 * Lists a new summary's action items in the meeting's task list and closes
 * the previous meeting's open items that this one settled.
 */
export async function extractSessionActionItems({
  model,
  sessionId,
  summary,
  sources,
  signal,
}: {
  model: LanguageModel;
  sessionId: string;
  summary: string;
  sources: Map<string, SummarySource>;
  signal?: AbortSignal;
}) {
  const run = Symbol(sessionId);
  latestRuns.set(sessionId, run);
  const [session] = await liveQueryClient.execute<SessionRow>(
    `SELECT session.owner_user_id,
       COALESCE(NULLIF(session.started_at, ''), session.created_at) AS date,
       self.name AS self_name
     FROM sessions AS session
     LEFT JOIN humans AS self
       ON self.id = session.owner_user_id AND self.deleted_at IS NULL
     WHERE session.id = ? AND session.deleted_at IS NULL`,
    [sessionId],
  );
  if (!session) return;
  const participants = await liveQueryClient.execute<{
    human_id: string;
    name: string;
  }>(
    `SELECT participant.human_id,
       COALESCE(NULLIF(human.name, ''), participant.display_name) AS name
     FROM session_participants AS participant
     LEFT JOIN humans AS human
       ON human.id = participant.human_id AND human.deleted_at IS NULL
     WHERE participant.session_id = ?
       AND participant.human_id <> ''
       AND participant.human_id <> ?
       AND participant.source <> 'excluded'
       AND participant.deleted_at IS NULL`,
    [sessionId, session.owner_user_id],
  );
  const owners: OwnerCandidate[] = [
    ...(session.owner_user_id
      ? [
          {
            humanId: session.owner_user_id,
            name: session.self_name?.trim() ?? "",
            self: true,
          },
        ]
      : []),
    ...participants
      .filter((participant) => participant.name.trim())
      .map((participant) => ({
        humanId: participant.human_id,
        name: participant.name.trim(),
        self: false,
      })),
  ];
  const previous = await loadPreviousMeetingContext(sessionId);
  const previousOpenItems = previous
    ? [...previous.openItemIds.keys()].map((id, index) => ({
        id,
        text: previous.meeting.openActionItems[index] ?? "",
      }))
    : [];

  const { items, addressed } = await extractActionItems({
    model,
    summary,
    meetingDate: session.date.slice(0, 10),
    owners,
    previousOpenItems,
    sources,
    signal,
  });
  // A regenerated summary started a newer run; this one's items are stale.
  if (signal?.aborted || latestRuns.get(sessionId) !== run) return;
  latestRuns.delete(sessionId);
  await saveExtractedActionItems({
    sessionId,
    items,
    addressedPreviousIds: addressed.flatMap(
      (id) => previous?.openItemIds.get(id) ?? [],
    ),
  });
}
