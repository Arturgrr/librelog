import { createRequire } from "node:module";
import { beforeEach, expect, it, vi } from "vitest";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

const mocks = vi.hoisted(() => ({
  execute: vi.fn(),
  busy: [] as string[],
  holdNote: vi.fn(async (_id: string, _held: boolean) => ({
    status: "ok",
    data: null,
  })),
}));

vi.mock("@anlg/plugin-server", () => ({
  commands: { holdNote: mocks.holdNote },
}));
vi.mock("~/db", () => ({ liveQueryClient: { execute: mocks.execute } }));
vi.mock("~/services/audio-retention", () => ({
  isSessionAudioIdle: (id: string) => !mocks.busy.includes(id),
}));
vi.mock("~/settings/servers/api", () => ({
  unwrap: async (result: Promise<{ data: unknown }>) => (await result).data,
}));

import { releaseRestedNotes } from "./sending";

const ago = (minutes: number) =>
  new Date(Date.now() - minutes * 60_000).toISOString();

let db: import("node:sqlite").DatabaseSync;

beforeEach(() => {
  mocks.busy = [];
  mocks.holdNote.mockClear();
  db = new DatabaseSync(":memory:");
  db.exec(`
    CREATE TABLE team_spaces (space_id TEXT);
    CREATE TABLE session_spaces (session_id TEXT, space_id TEXT, held INTEGER, created_at TEXT);
    CREATE TABLE sessions (id TEXT, updated_at TEXT, deleted_at TEXT);
    CREATE TABLE session_documents (session_id TEXT, updated_at TEXT);
    CREATE TABLE transcripts (session_id TEXT, updated_at TEXT);
    INSERT INTO team_spaces VALUES ('acme');
  `);
  mocks.execute.mockImplementation(async (sql: string) =>
    db.prepare(sql).all(),
  );
});

function note(id: string, minutes: number, space = "acme", held = 1) {
  db.prepare("INSERT INTO session_spaces VALUES (?, ?, ?, ?)").run(
    id,
    space,
    held,
    ago(60),
  );
  db.prepare("INSERT INTO sessions VALUES (?, ?, NULL)").run(id, ago(minutes));
}

it("lets go of a company's note only after it was left alone", async () => {
  note("rested", 10);
  note("edited", 1);
  note("writing", 10);
  db.prepare("INSERT INTO session_documents VALUES ('writing', ?)").run(ago(1));
  note("transcribed", 10);
  db.prepare("INSERT INTO transcripts VALUES ('transcribed', ?)").run(ago(1));
  note("recording", 10);
  mocks.busy = ["recording"];
  note("sent", 10, "acme", 0);
  note("left", 10, "gone");

  await releaseRestedNotes();

  expect(mocks.holdNote.mock.calls).toEqual([["rested", false]]);
});
