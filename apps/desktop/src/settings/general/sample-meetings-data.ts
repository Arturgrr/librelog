import { executeTransaction, liveQueryClient } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import {
  loadLocalWorkspaceId,
  normalizeUserId,
} from "~/devtools-bar/recurring-notes";
import {
  deleteNamedFolder,
  ensureFolderCatalog,
} from "~/session/folder-catalog";
import { softDeleteSession } from "~/session/queries";
import { deleteTrashedSessionForever } from "~/session/trash";

type SqlStatement = { sql: string; params: unknown[] };

// Every sample row carries this marker in its id, so removal finds exactly
// what loading wrote and never touches the person's own notes or contacts.
const MARKER = "librelog-sample";
export const SAMPLE_FOLDER = "Sample meetings";
const DAY_MS = 24 * 60 * 60 * 1000;
const MINUTE_MS = 60 * 1000;

type SamplePerson = { key: string; name: string; email: string; job: string };

const PEOPLE: SamplePerson[] = [
  {
    key: "ana",
    name: "Ana Souza",
    email: "ana@example.com",
    job: "Product Manager",
  },
  {
    key: "ben",
    name: "Ben Carter",
    email: "ben@example.com",
    job: "Engineering Lead",
  },
  {
    key: "chloe",
    name: "Chloe Martin",
    email: "chloe@example.com",
    job: "Designer",
  },
];

type SampleMeeting = {
  key: string;
  title: string;
  daysAgo: number;
  minutes: number;
  people: string[];
  memo: string;
  summary: string;
  // `null` is you, on the microphone; a key is someone on the call.
  lines: Array<[string | null, string]>;
};

export const SAMPLE_MEETINGS: SampleMeeting[] = [
  {
    key: "weekly-sync",
    title: "Sample · Weekly product sync",
    daysAgo: 1,
    minutes: 30,
    people: ["ana", "ben", "chloe"],
    memo: "- Check beta feedback\n- Launch date?",
    summary: [
      "## Decisions",
      "- The public beta opens on **Monday**.",
      "- Onboarding keeps the shorter three-step flow.",
      "",
      "## Action items",
      "- [ ] Ben: fix the export crash before Friday",
      "- [ ] Chloe: final pass on the empty states",
      "- [ ] Ana: write the beta announcement",
      "",
      "## Open questions",
      "- Do we need a waitlist, or open the beta to everyone?",
    ].join("\n"),
    lines: [
      ["ana", "Thanks for joining. Let's look at the beta feedback first."],
      [null, "Most people liked the shorter onboarding."],
      [
        "chloe",
        "Then let's keep the three-step flow and polish the empty states.",
      ],
      [
        "ben",
        "One blocker: exports crash on very long notes. I'll fix it before Friday.",
      ],
      ["ana", "Great. If that lands, we open the beta on Monday."],
      [null, "Do we need a waitlist, or do we open it to everyone?"],
      [
        "ana",
        "Let's decide that next week. I'll write the announcement meanwhile.",
      ],
    ],
  },
  {
    key: "customer-call",
    title: "Sample · Customer call with Northwind",
    daysAgo: 3,
    minutes: 25,
    people: ["ana"],
    memo: "Ask about the team plan and SSO.",
    summary: [
      "## Summary",
      "Northwind's support team records about **40 calls a week** and wants searchable notes.",
      "",
      "## Needs",
      "- Single sign-on for the whole team",
      "- Exports in Word for their weekly report",
      "",
      "## Next steps",
      "- [ ] Ana: send pricing for the team plan",
      "- [ ] You: share the security overview",
    ].join("\n"),
    lines: [
      [
        null,
        "Thanks for taking the time. How does your team handle call notes today?",
      ],
      [
        "ana",
        "Mostly by hand. We record about forty calls a week and nobody can search them.",
      ],
      [null, "What would make this an easy yes for you?"],
      ["ana", "Single sign-on, and Word exports for our weekly report."],
      [
        null,
        "Understood. I'll send the security overview, and you'll get pricing for the team plan.",
      ],
    ],
  },
  {
    key: "design-review",
    title: "Sample · Design review: new sidebar",
    daysAgo: 6,
    minutes: 40,
    people: ["chloe", "ben"],
    memo: "",
    summary: [
      "## Decisions",
      "- Folders move to the top of the sidebar.",
      "- Search stays one keystroke away.",
      "",
      "## Action items",
      "- [ ] Chloe: prototype the collapsed state",
      "- [ ] Ben: estimate the drag-and-drop work",
      "",
      "## Open questions",
      "- Should pinned notes have their own section?",
    ].join("\n"),
    lines: [
      ["chloe", "The main change is moving folders to the top."],
      [
        "ben",
        "That works. Drag and drop is the expensive part; I'll estimate it.",
      ],
      [null, "Should pinned notes get their own section?"],
      [
        "chloe",
        "Maybe. I'll prototype the collapsed state first and we'll see.",
      ],
    ],
  },
];

function sampleId(workspaceId: string, value: string): string {
  return `${workspaceId}:${MARKER}-${value}`;
}

const SAMPLE_SESSION_PATTERN = `%:${MARKER}-meeting-%`;
const SAMPLE_HUMAN_PATTERN = `%:${MARKER}-person-%`;

export async function countSampleMeetings(): Promise<number> {
  const [row] = await liveQueryClient.execute<{ count: number }>(
    `SELECT COUNT(*) AS count FROM sessions WHERE id LIKE ? AND deleted_at IS NULL`,
    [SAMPLE_SESSION_PATTERN],
  );
  return row?.count ?? 0;
}

export async function loadSampleMeetings(now = new Date()): Promise<void> {
  const workspaceId = await loadLocalWorkspaceId();
  const ownerUserId = normalizeUserId(null, workspaceId);
  await ensureFolderCatalog(SAMPLE_FOLDER);
  const statements = buildSampleStatements({ workspaceId, ownerUserId, now });
  await enqueueDatabaseWrite(MARKER, () => executeTransaction(statements));
}

export function buildSampleStatements({
  workspaceId,
  ownerUserId,
  now,
}: {
  workspaceId: string;
  ownerUserId: string;
  now: Date;
}): SqlStatement[] {
  const stamp = now.toISOString();
  const humanIds = new Map(
    PEOPLE.map((person) => [
      person.key,
      sampleId(workspaceId, `person-${person.key}`),
    ]),
  );
  const statements: SqlStatement[] = PEOPLE.map((person) => ({
    sql: `
      INSERT INTO humans (
        id, workspace_id, owner_user_id, name, email, job_title, created_at,
        updated_at, deleted_at
      )
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, NULL)
      ON CONFLICT(id) DO UPDATE SET
        name = excluded.name, email = excluded.email,
        job_title = excluded.job_title, updated_at = excluded.updated_at,
        deleted_at = NULL
    `,
    params: [
      humanIds.get(person.key),
      workspaceId,
      ownerUserId,
      person.name,
      person.email,
      person.job,
      stamp,
      stamp,
    ],
  }));

  for (const meeting of SAMPLE_MEETINGS) {
    const sessionId = sampleId(workspaceId, `meeting-${meeting.key}`);
    const startedAt = now.getTime() - meeting.daysAgo * DAY_MS;
    const endedAt = startedAt + meeting.minutes * MINUTE_MS;
    const createdAt = new Date(startedAt).toISOString();
    statements.push({
      sql: `
        INSERT INTO sessions (
          id, workspace_id, owner_user_id, title, folder_path, created_at,
          updated_at, started_at, ended_at, deleted_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)
        ON CONFLICT(id) DO UPDATE SET
          title = excluded.title, folder_path = excluded.folder_path,
          created_at = excluded.created_at, updated_at = excluded.updated_at,
          started_at = excluded.started_at, ended_at = excluded.ended_at,
          deleted_at = NULL
      `,
      params: [
        sessionId,
        workspaceId,
        ownerUserId,
        meeting.title,
        SAMPLE_FOLDER,
        createdAt,
        createdAt,
        createdAt,
        new Date(endedAt).toISOString(),
      ],
    });
    statements.push(
      documentStatement(sessionId, sessionId, "note", "", meeting.memo, {
        ownerUserId,
        createdAt,
      }),
      documentStatement(
        `${sessionId}:summary`,
        sessionId,
        "summary",
        "Summary",
        meeting.summary,
        { ownerUserId, createdAt },
      ),
    );
    for (const key of meeting.people) {
      const person = PEOPLE.find((candidate) => candidate.key === key)!;
      statements.push({
        sql: `
          INSERT INTO session_participants (
            id, workspace_id, owner_user_id, session_id, human_id,
            display_name, email, source, created_at, updated_at, deleted_at
          )
          SELECT ?, session.workspace_id, ?, session.id, ?, ?, ?, 'manual', ?, ?, NULL
          FROM sessions AS session WHERE session.id = ?
          ON CONFLICT(id) DO UPDATE SET deleted_at = NULL,
            updated_at = excluded.updated_at
        `,
        params: [
          `${sessionId}:${key}`,
          ownerUserId,
          humanIds.get(key),
          person.name,
          person.email,
          createdAt,
          createdAt,
          sessionId,
        ],
      });
    }
    statements.push(
      transcriptStatement({
        meeting,
        sessionId,
        ownerUserId,
        startedAt,
        endedAt,
        createdAt,
        humanIds,
      }),
    );
  }
  return statements;
}

function documentStatement(
  id: string,
  sessionId: string,
  kind: "note" | "summary",
  title: string,
  body: string,
  { ownerUserId, createdAt }: { ownerUserId: string; createdAt: string },
): SqlStatement {
  return {
    sql: `
      INSERT INTO session_documents (
        id, workspace_id, session_id, kind, title, body_format, body,
        sort_order, created_by, updated_by, created_at, updated_at, deleted_at
      )
      SELECT ?, session.workspace_id, session.id, ?, ?, 'markdown', ?, 0, ?, ?,
        ?, ?, NULL
      FROM sessions AS session WHERE session.id = ?
      ON CONFLICT(id) DO UPDATE SET
        body_format = excluded.body_format, body = excluded.body,
        updated_at = excluded.updated_at, deleted_at = NULL
    `,
    params: [
      id,
      kind,
      title,
      body,
      ownerUserId,
      ownerUserId,
      createdAt,
      createdAt,
      sessionId,
    ],
  };
}

/**
 * One word per token, spread evenly over the meeting. Lines from the call
 * are pinned to their speaker with the same hint a person's own speaker
 * assignment writes, so the transcript shows names, not "Speaker 1".
 */
function transcriptStatement({
  meeting,
  sessionId,
  ownerUserId,
  startedAt,
  endedAt,
  createdAt,
  humanIds,
}: {
  meeting: SampleMeeting;
  sessionId: string;
  ownerUserId: string;
  startedAt: number;
  endedAt: number;
  createdAt: string;
  humanIds: Map<string, string | undefined>;
}): SqlStatement {
  const transcriptId = `${sessionId}:transcript`;
  const tokens = meeting.lines.flatMap(([speaker, text], line) =>
    text.split(/\s+/).map((word) => ({ speaker, line, word })),
  );
  const span = (endedAt - startedAt) / Math.max(tokens.length, 1);
  const words = tokens.map((token, index) => ({
    id: `${transcriptId}:w${index}`,
    text: ` ${token.word}`,
    start_ms: Math.round(index * span),
    end_ms: Math.round((index + 1) * span),
    channel: token.speaker === null ? 0 : 1,
  }));
  const hints = meeting.lines.flatMap(([speaker], line) => {
    if (speaker === null) return [];
    const wordIds = words
      .filter((_, index) => tokens[index]!.line === line)
      .map((word) => word.id);
    return [
      {
        id: `${wordIds[0]}:user_speaker_assignment:segment`,
        word_id: wordIds[0],
        type: "user_speaker_assignment",
        value: JSON.stringify({
          human_id: humanIds.get(speaker),
          scope: "segment",
          word_ids: wordIds,
          extend_to_adjacent: false,
        }),
      },
    ];
  });
  return {
    sql: `
      INSERT INTO transcripts (
        id, workspace_id, owner_user_id, session_id, source, provider, model,
        language, started_at_ms, ended_at_ms, audio_attachment_id, memo,
        words_json, speaker_hints_json, metadata_json, created_at, updated_at,
        deleted_at
      )
      SELECT ?, session.workspace_id, ?, session.id, 'sample', '', '', 'en',
        ?, ?, '', '', ?, ?, '{}', ?, ?, NULL
      FROM sessions AS session WHERE session.id = ?
      ON CONFLICT(id) DO UPDATE SET
        words_json = excluded.words_json,
        speaker_hints_json = excluded.speaker_hints_json,
        updated_at = excluded.updated_at, deleted_at = NULL
    `,
    params: [
      transcriptId,
      ownerUserId,
      startedAt,
      endedAt,
      JSON.stringify(words),
      JSON.stringify(hints),
      createdAt,
      createdAt,
      sessionId,
    ],
  };
}

/**
 * Deletes the sample meetings for good, the way emptying the Trash does,
 * then their people and the sample folder once nothing else is filed there.
 */
export async function removeSampleMeetings(): Promise<void> {
  const sessions = await liveQueryClient.execute<{
    id: string;
    deleted_at: string | null;
  }>(`SELECT id, deleted_at FROM sessions WHERE id LIKE ?`, [
    SAMPLE_SESSION_PATTERN,
  ]);
  for (const session of sessions) {
    if (!session.deleted_at) await softDeleteSession(session.id);
    await deleteTrashedSessionForever(session.id);
  }

  const now = new Date().toISOString();
  await enqueueDatabaseWrite(MARKER, () =>
    executeTransaction([
      {
        sql: `UPDATE humans SET deleted_at = ?, updated_at = ? WHERE id LIKE ? AND deleted_at IS NULL`,
        params: [now, now, SAMPLE_HUMAN_PATTERN],
      },
    ]),
  );

  const [others] = await liveQueryClient.execute<{ count: number }>(
    `SELECT COUNT(*) AS count FROM sessions WHERE folder_path = ? AND deleted_at IS NULL`,
    [SAMPLE_FOLDER],
  );
  if (!others?.count) await deleteNamedFolder(SAMPLE_FOLDER);
}
