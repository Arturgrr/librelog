import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");
type Params = import("node:sqlite").SQLInputValue[];

const mocks = vi.hoisted(() => ({
  db: null as unknown as import("node:sqlite").DatabaseSync,
}));

vi.mock("~/db", () => ({
  liveQueryClient: {
    execute: async (sql: string, params: Params = []) =>
      mocks.db.prepare(sql).all(...params),
  },
  executeTransaction: async (statements: { sql: string; params: Params }[]) =>
    statements.map(({ sql, params }) =>
      Number(mocks.db.prepare(sql).run(...params).changes),
    ),
  useLiveQuery: vi.fn(),
}));

import { loadSessionChapters, saveSessionChapters } from "./storage";

beforeEach(() => {
  mocks.db = new DatabaseSync(":memory:");
  mocks.db.exec(
    `CREATE TABLE sessions (
      id TEXT PRIMARY KEY NOT NULL,
      deleted_at TEXT
    );
    INSERT INTO sessions (id) VALUES ('session-1');`,
  );
  mocks.db.exec(
    readFileSync(
      resolve(
        process.cwd(),
        "../../crates/db-app/migrations/20261128120000_session_chapters.sql",
      ),
      "utf8",
    ),
  );
});

afterEach(() => {
  mocks.db.close();
});

test("chapters saved with a session read back, in the snake_case document the CLI parses", async () => {
  await expect(loadSessionChapters("session-1")).resolves.toEqual({
    refined: false,
    chapters: [],
  });

  const stored = {
    refined: true,
    chapters: [
      { title: "Budget", summary: "Costs for Q3.", startMs: 0 },
      { title: "Hiring", summary: "", startMs: 185_000 },
    ],
  };
  await saveSessionChapters("session-1", stored);

  await expect(loadSessionChapters("session-1")).resolves.toEqual(stored);
  const row = mocks.db
    .prepare("SELECT chapters_json FROM sessions WHERE id = 'session-1'")
    .get() as { chapters_json: string };
  expect(JSON.parse(row.chapters_json).chapters[1]).toEqual({
    title: "Hiring",
    summary: "",
    start_ms: 185_000,
  });

  mocks.db.exec(
    "UPDATE sessions SET chapters_json = 'not json' WHERE id = 'session-1'",
  );
  await expect(loadSessionChapters("session-1")).resolves.toEqual({
    refined: false,
    chapters: [],
  });
});
