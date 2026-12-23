import { createRequire } from "node:module";
import { expect, it, vi } from "vitest";

import { getSessionParticipantHumanIds } from "./queries";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

const database = vi.hoisted(() => ({
  current: null as InstanceType<
    typeof import("node:sqlite").DatabaseSync
  > | null,
}));

vi.mock("~/db", () => ({
  liveQueryClient: {
    execute: async (sql: string, params: string[]) =>
      database.current!.prepare(sql).all(...params),
  },
}));

// The query once had a parenthesis too many, which mocked tests can't see: it
// failed for every meeting.
it("reads who else was in the meeting, without the owner under any of their emails", async () => {
  const db = new DatabaseSync(":memory:");
  database.current = db;
  db.exec(`
    CREATE TABLE sessions (id TEXT, owner_user_id TEXT, deleted_at TEXT);
    CREATE TABLE humans (id TEXT, email TEXT, metadata_json TEXT, deleted_at TEXT);
    CREATE TABLE session_participants (
      session_id TEXT, human_id TEXT, email TEXT, source TEXT, deleted_at TEXT
    );
    INSERT INTO sessions VALUES ('s', 'me', NULL);
    INSERT INTO humans VALUES
      ('me', 'me@x.com', '{"additionalEmails":["alt@x.com"]}', NULL),
      ('ana', 'ana@x.com', '{}', NULL),
      ('me-again', 'ME@x.com', '{}', NULL),
      ('me-alt', 'alt@x.com', '{}', NULL);
    INSERT INTO session_participants VALUES
      ('s', 'me', 'work@x.com', 'manual', NULL),
      ('s', 'ana', '', 'manual', NULL),
      ('s', 'me-again', '', 'manual', NULL),
      ('s', 'me-alt', '', 'manual', NULL),
      ('s', 'me-at-work', 'work@x.com', 'manual', NULL),
      ('s', 'no-email', '', 'manual', NULL),
      ('s', 'left-out', '', 'excluded', NULL);
  `);

  expect(await getSessionParticipantHumanIds("s")).toEqual(["ana", "no-email"]);
});
