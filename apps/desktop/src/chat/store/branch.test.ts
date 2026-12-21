import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

const db = vi.hoisted(() => ({ current: null as null | DatabaseSync }));

vi.mock("~/db", () => ({
  executeTransaction: async (
    statements: Array<{ sql: string; params: unknown[] }>,
  ) => {
    for (const { sql, params } of statements) {
      db.current!.prepare(sql).run(...(params as never[]));
    }
  },
  liveQueryClient: { execute: vi.fn() },
  useLiveQuery: vi.fn(),
}));

vi.mock("~/db/write-queue", () => ({
  enqueueDatabaseWrite: (_key: string, write: () => Promise<unknown>) =>
    write(),
}));

import { branchChatGroup, setChatGroupArchived } from "./queries";

type DatabaseSync = InstanceType<typeof import("node:sqlite").DatabaseSync>;

function database() {
  const sqlite = new DatabaseSync(":memory:");
  sqlite.exec(`
    CREATE TABLE chat_groups (
      id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL DEFAULT '',
      owner_user_id TEXT NOT NULL DEFAULT '', title TEXT NOT NULL DEFAULT '',
      created_at TEXT, updated_at TEXT, deleted_at TEXT, archived_at TEXT
    );
    CREATE TABLE chat_messages (
      id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL DEFAULT '',
      chat_group_id TEXT, owner_user_id TEXT, role TEXT, content TEXT,
      metadata_json TEXT, parts_json TEXT, status TEXT, created_at TEXT,
      updated_at TEXT, deleted_at TEXT
    );
    INSERT INTO chat_groups (id, owner_user_id, title) VALUES ('g', 'u', 'Plan');
    INSERT INTO chat_messages
      (id, chat_group_id, owner_user_id, role, content, metadata_json,
       parts_json, status, created_at, deleted_at)
    VALUES
      ('m1', 'g', 'u', 'user', 'Q1', '{}', '[]', 'ready', '2026-01-01T00:00:01Z', NULL),
      ('m2', 'g', 'u', 'assistant', 'A1', '{}', '[]', 'ready', '2026-01-01T00:00:02Z', NULL),
      ('gone', 'g', 'u', 'user', 'X', '{}', '[]', 'ready', '2026-01-01T00:00:02Z', '2026'),
      ('m3', 'g', 'u', 'user', 'Q2', '{}', '[]', 'ready', '2026-01-01T00:00:03Z', NULL);
  `);
  db.current = sqlite;
  return sqlite;
}

describe("chat branches and archive", () => {
  it("copies the messages up to the chosen one into a new chat", async () => {
    const sqlite = database();
    const id = await branchChatGroup({
      sourceGroupId: "g",
      messageId: "m2",
      title: "Plan (branch)",
    });
    expect(
      sqlite
        .prepare("SELECT title, owner_user_id FROM chat_groups WHERE id = ?")
        .get(id),
    ).toEqual({ title: "Plan (branch)", owner_user_id: "u" });
    const copied = sqlite
      .prepare(
        "SELECT content FROM chat_messages WHERE chat_group_id = ? ORDER BY created_at",
      )
      .all(id)
      .map((row) => (row as { content: string }).content);
    expect(copied).toEqual(["Q1", "A1"]);
    expect(
      sqlite
        .prepare(
          "SELECT count(*) AS n FROM chat_messages WHERE chat_group_id = 'g'",
        )
        .get(),
    ).toEqual({ n: 4 });
  });

  it("archives a chat and brings it back", async () => {
    const sqlite = database();
    const archived = () =>
      (
        sqlite
          .prepare("SELECT archived_at FROM chat_groups WHERE id = 'g'")
          .get() as {
          archived_at: string | null;
        }
      ).archived_at;
    await setChatGroupArchived("g", true);
    expect(archived()).not.toBeNull();
    await setChatGroupArchived("g", false);
    expect(archived()).toBeNull();
  });
});
