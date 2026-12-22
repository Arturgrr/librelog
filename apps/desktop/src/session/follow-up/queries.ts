import type { PreviousMeeting } from "@anlg/plugin-template";

import { executeTransaction, liveQueryClient, useLiveQuery } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { stripSummaryMarkers } from "~/session/citations/markers";
import { loadSessionContentSnapshot } from "~/session/content-queries";
import { sameSpaceSql } from "~/spaces/queries";
import { SUMMARY_ACTION_ITEM_SOURCE } from "~/tasks/sync";

export type LinkedMeeting = { id: string; title: string; date: string };

const MAX_PREVIOUS_SUMMARY_CHARS = 4_000;
const SUGGESTION_WINDOW_DAYS = 60;
const EMPTY_MEETINGS: LinkedMeeting[] = [];

const MEETING_DATE = "COALESCE(NULLIF(started_at, ''), created_at)";

export function useFollowUpOf(sessionId: string): LinkedMeeting | null {
  const { data = null } = useLiveQuery<LinkedMeeting, LinkedMeeting | null>({
    sql: `
      SELECT previous.id, previous.title,
        COALESCE(NULLIF(previous.started_at, ''), previous.created_at) AS date
      FROM sessions AS current
      JOIN sessions AS previous
        ON previous.id = current.follow_up_of AND previous.deleted_at IS NULL
      WHERE current.id = ? AND current.deleted_at IS NULL
      LIMIT 1
    `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => rows[0] ?? null,
  });
  return data;
}

export function useFollowUps(sessionId: string): LinkedMeeting[] {
  const { data = EMPTY_MEETINGS } = useLiveQuery<
    LinkedMeeting,
    LinkedMeeting[]
  >({
    sql: `
        SELECT id, title, ${MEETING_DATE} AS date
        FROM sessions
        WHERE follow_up_of = ? AND follow_up_of <> '' AND deleted_at IS NULL
        ORDER BY date, id
      `,
    params: [sessionId],
    enabled: Boolean(sessionId),
  });
  return data;
}

/** Past meetings to continue from, newest first, matching the search by title. */
export function usePastMeetings(
  sessionId: string,
  search: string,
): LinkedMeeting[] {
  const { data = EMPTY_MEETINGS } = useLiveQuery<
    LinkedMeeting,
    LinkedMeeting[]
  >({
    sql: `
        SELECT id, title, ${MEETING_DATE} AS date
        FROM sessions
        WHERE deleted_at IS NULL
          AND id <> ?
          AND follow_up_of <> ?
          AND ${sameSpaceSql("sessions.id", "?")}
          AND instr(lower(title), lower(?)) > 0
        ORDER BY date DESC, id
        LIMIT 30
      `,
    params: [sessionId, sessionId, sessionId, search.trim()],
    enabled: Boolean(sessionId),
  });
  return data;
}

export function setFollowUpOf(sessionId: string, previousId: string | null) {
  return enqueueDatabaseWrite(`session:${sessionId}`, () =>
    executeTransaction([
      {
        sql: `
          UPDATE sessions SET follow_up_of = ?, updated_at = ?
          WHERE id = ? AND deleted_at IS NULL
        `,
        params: [previousId ?? "", new Date().toISOString(), sessionId],
      },
    ]),
  );
}

export function dismissFollowUpSuggestion(
  sessionId: string,
  candidateId: string,
) {
  return enqueueDatabaseWrite(`session:${sessionId}`, () =>
    executeTransaction([
      {
        sql: `
          UPDATE sessions
          SET metadata_json = json_set(
            CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
            '$.dismissedFollowUpSuggestion', ?
          )
          WHERE id = ? AND deleted_at IS NULL
        `,
        params: [candidateId, sessionId],
      },
    ]),
  );
}

export type FollowUpCandidate = {
  id: string;
  title: string;
  date: string;
  seriesId: string;
  participantIds: string[];
};

function normalizeTitle(title: string): string {
  return title
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
}

/**
 * Picks the recent meeting a new one most likely continues: the same calendar
 * series first, then the same title, then the same people (two or more).
 * Candidates come newest first.
 */
export function pickFollowUpCandidate(
  current: Omit<FollowUpCandidate, "id" | "date">,
  candidates: FollowUpCandidate[],
): FollowUpCandidate | null {
  if (current.seriesId) {
    const series = candidates.find(
      (candidate) => candidate.seriesId === current.seriesId,
    );
    if (series) return series;
  }
  const title = normalizeTitle(current.title);
  if (title) {
    const sameTitle = candidates.find(
      (candidate) => normalizeTitle(candidate.title) === title,
    );
    if (sameTitle) return sameTitle;
  }
  const people = new Set(current.participantIds);
  if (people.size >= 2) {
    const samePeople = candidates.find(
      (candidate) =>
        candidate.participantIds.length === people.size &&
        candidate.participantIds.every((id) => people.has(id)),
    );
    if (samePeople) return samePeople;
  }
  return null;
}

type CandidateRow = {
  id: string;
  title: string;
  date: string;
  series_id: string;
  participant_ids: string;
  follow_up_of: string;
  dismissed: string | null;
};

const CANDIDATE_COLUMNS = `
  session.id,
  session.title,
  COALESCE(NULLIF(session.started_at, ''), session.created_at) AS date,
  session.series_id,
  session.follow_up_of,
  CASE WHEN json_valid(session.metadata_json)
    THEN json_extract(session.metadata_json, '$.dismissedFollowUpSuggestion')
  END AS dismissed,
  COALESCE((
    SELECT json_group_array(participant.human_id)
    FROM session_participants AS participant
    WHERE participant.session_id = session.id
      AND participant.human_id <> ''
      AND participant.human_id <> session.owner_user_id
      AND participant.source <> 'excluded'
      AND participant.deleted_at IS NULL
  ), '[]') AS participant_ids
`;

function toCandidate(row: CandidateRow): FollowUpCandidate {
  let participantIds: string[] = [];
  try {
    participantIds = [...new Set(JSON.parse(row.participant_ids) as string[])];
  } catch {}
  return {
    id: row.id,
    title: row.title,
    date: row.date,
    seriesId: row.series_id,
    participantIds,
  };
}

/** The meeting this one likely continues, unless it is linked or the user said no. */
export function useFollowUpSuggestion(sessionId: string): LinkedMeeting | null {
  const { data = null } = useLiveQuery<CandidateRow, LinkedMeeting | null>({
    sql: `
      WITH current AS (
        SELECT ${CANDIDATE_COLUMNS}
        FROM sessions AS session
        WHERE session.id = ? AND session.deleted_at IS NULL
      )
      SELECT * FROM current
      UNION ALL
      SELECT * FROM (
        SELECT ${CANDIDATE_COLUMNS}
        FROM sessions AS session, current
        WHERE session.deleted_at IS NULL
          AND session.id <> current.id
          AND session.follow_up_of <> current.id
          AND ${sameSpaceSql("session.id", "current.id")}
          AND COALESCE(NULLIF(session.started_at, ''), session.created_at) < current.date
          AND COALESCE(NULLIF(session.started_at, ''), session.created_at)
            >= strftime('%Y-%m-%dT%H:%M:%fZ', current.date, '-${SUGGESTION_WINDOW_DAYS} days')
        ORDER BY date DESC
        LIMIT 50
      )
    `,
    params: [sessionId],
    enabled: Boolean(sessionId),
    mapRows: (rows) => {
      const current = rows.find((row) => row.id === sessionId);
      const candidates = rows.filter((row) => row.id !== sessionId);
      if (!current || current.follow_up_of) return null;
      const picked = pickFollowUpCandidate(
        toCandidate(current),
        candidates.map(toCandidate),
      );
      if (!picked || picked.id === current.dismissed) return null;
      return { id: picked.id, title: picked.title, date: picked.date };
    },
  });
  return data;
}

export type PreviousOpenItemRecord = {
  id: string;
  text: string;
  ownerName: string;
  dueAt: string;
};

export async function loadOpenActionItems(
  sessionId: string,
): Promise<PreviousOpenItemRecord[]> {
  const rows = await liveQueryClient.execute<{
    id: string;
    text: string;
    owner_name: string;
    due_at: string;
  }>(
    `
      SELECT item.id, item.text, item.due_at,
        COALESCE(NULLIF(human.name, ''), item.assignee_name) AS owner_name
      FROM action_items AS item
      LEFT JOIN humans AS human
        ON human.id = item.assignee_human_id AND human.deleted_at IS NULL
      WHERE item.session_id = ?
        AND item.source_type = ?
        AND item.status <> 'done'
        AND item.deleted_at IS NULL
      ORDER BY item.source_order, item.id
    `,
    [sessionId, SUMMARY_ACTION_ITEM_SOURCE],
  );
  return rows.map((row) => ({
    id: row.id,
    text: row.text,
    ownerName: row.owner_name,
    dueAt: row.due_at,
  }));
}

export function formatOpenItem(item: PreviousOpenItemRecord): string {
  return [
    item.ownerName ? `${item.ownerName}: ${item.text}` : item.text,
    item.dueAt ? ` (due ${item.dueAt})` : "",
  ].join("");
}

type FollowUpRow = {
  previous_id: string;
  previous_title: string;
  previous_date: string;
  previous_sensitive: number;
  sensitive: number;
};

async function loadPreviousMeetingRow(
  sessionId: string,
): Promise<FollowUpRow | null> {
  const rows = await liveQueryClient.execute<FollowUpRow>(
    `
      SELECT previous.id AS previous_id, previous.title AS previous_title,
        COALESCE(NULLIF(previous.started_at, ''), previous.created_at) AS previous_date,
        previous.sensitive AS previous_sensitive,
        current.sensitive AS sensitive
      FROM sessions AS current
      JOIN sessions AS previous
        ON previous.id = current.follow_up_of AND previous.deleted_at IS NULL
        AND ${sameSpaceSql("previous.id", "current.id")}
      WHERE current.id = ? AND current.deleted_at IS NULL
      LIMIT 1
    `,
    [sessionId],
  );
  const row = rows[0];
  // A sensitive meeting's notes stay out of a meeting that is not sensitive.
  if (!row || (Number(row.previous_sensitive) && !Number(row.sensitive))) {
    return null;
  }
  return row;
}

/**
 * The previous meeting a follow-up continues, for its summary prompt: a short
 * summary and the action items still open, with prompt ids `p1`, `p2`… that
 * map back to the stored items.
 */
export async function loadPreviousMeetingContext(sessionId: string): Promise<{
  meeting: PreviousMeeting;
  openItemIds: Map<string, string>;
} | null> {
  const row = await loadPreviousMeetingRow(sessionId);
  if (!row) return null;
  const [snapshot, openItems] = await Promise.all([
    loadSessionContentSnapshot(row.previous_id, {
      includeTranscriptWords: false,
    }),
    loadOpenActionItems(row.previous_id),
  ]);
  const summary = stripSummaryMarkers(
    [...(snapshot?.enhancedNotes ?? [])]
      .sort((left, right) => left.position - right.position)
      .map((note) => note.markdown.trim())
      .find(Boolean) ??
      snapshot?.rawMarkdown.trim() ??
      "",
  );
  return {
    meeting: {
      title: row.previous_title.trim() || "Untitled",
      date: row.previous_date ? row.previous_date.slice(0, 10) : null,
      summary:
        summary.length > MAX_PREVIOUS_SUMMARY_CHARS
          ? `${summary.slice(0, MAX_PREVIOUS_SUMMARY_CHARS).trimEnd()}…`
          : summary,
      openActionItems: openItems.map(formatOpenItem),
    },
    openItemIds: new Map(
      openItems.map((item, index) => [`p${index + 1}`, item.id]),
    ),
  };
}
