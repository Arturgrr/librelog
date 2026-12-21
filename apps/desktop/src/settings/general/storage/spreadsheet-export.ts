import { liveQueryClient } from "~/db";

export type SpreadsheetKind = "meetings" | "tasks" | "dictations";

type Row = Record<string, string | number | null>;

const QUERIES: Record<SpreadsheetKind, { columns: string[]; sql: string }> = {
  meetings: {
    columns: [
      "id",
      "title",
      "kind",
      "created_at",
      "started_at",
      "ended_at",
      "duration_minutes",
      "folder",
      "participants",
    ],
    sql: `
      SELECT
        session.id,
        session.title,
        session.kind,
        session.created_at,
        session.started_at,
        session.ended_at,
        CASE
          WHEN session.started_at <> '' AND session.ended_at <> ''
          THEN ROUND((julianday(session.ended_at) - julianday(session.started_at)) * 1440, 1)
          ELSE NULL
        END AS duration_minutes,
        session.folder_path AS folder,
        COALESCE((
          SELECT group_concat(name, '; ')
          FROM (
            SELECT COALESCE(NULLIF(human.name, ''), participant.display_name) AS name
            FROM session_participants AS participant
            LEFT JOIN humans AS human
              ON human.id = participant.human_id AND human.deleted_at IS NULL
            WHERE participant.session_id = session.id
              AND participant.source <> 'excluded'
              AND participant.deleted_at IS NULL
            ORDER BY name
          )
        ), '') AS participants
      FROM sessions AS session
      WHERE session.deleted_at IS NULL
      ORDER BY session.created_at DESC
    `,
  },
  tasks: {
    columns: [
      "id",
      "text",
      "status",
      "due_at",
      "completed_at",
      "assignee",
      "meeting",
      "created_at",
    ],
    sql: `
      SELECT
        item.id,
        item.text,
        item.status,
        item.due_at,
        item.completed_at,
        COALESCE(human.name, '') AS assignee,
        COALESCE(session.title, '') AS meeting,
        item.created_at
      FROM action_items AS item
      LEFT JOIN humans AS human
        ON human.id = item.assignee_human_id AND human.deleted_at IS NULL
      LEFT JOIN sessions AS session
        ON session.id = item.session_id AND session.deleted_at IS NULL
      WHERE item.deleted_at IS NULL
      ORDER BY item.created_at DESC
    `,
  },
  dictations: {
    columns: [
      "id",
      "created_at",
      "duration_seconds",
      "app",
      "provider",
      "model",
      "language",
      "raw_text",
      "final_text",
    ],
    sql: `
      SELECT
        id,
        created_at,
        ROUND(duration_ms / 1000.0, 1) AS duration_seconds,
        COALESCE(target_app_name, '') AS app,
        COALESCE(provider, '') AS provider,
        COALESCE(model, '') AS model,
        COALESCE(language, '') AS language,
        raw_text,
        final_text
      FROM dictation_history
      ORDER BY created_at DESC
    `,
  },
};

function field(value: string | number | null | undefined): string {
  if (value === null || value === undefined) return "";
  const text = String(value);
  // A leading =, +, - or @ would run as a formula in a spreadsheet app.
  const safe = /^[=+\-@\t\r]/.test(text) ? `'${text}` : text;
  return /[",\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

export function renderCsv(columns: string[], rows: Row[]): string {
  return [
    columns.join(","),
    ...rows.map((row) => columns.map((column) => field(row[column])).join(",")),
    "",
  ].join("\r\n");
}

/** Every meeting, task or dictation as a CSV file, newest first. */
export async function buildSpreadsheet(
  kind: SpreadsheetKind,
): Promise<{ csv: string; count: number }> {
  const { columns, sql } = QUERIES[kind];
  const rows = await liveQueryClient.execute<Row>(sql, []);
  return { csv: renderCsv(columns, rows), count: rows.length };
}
