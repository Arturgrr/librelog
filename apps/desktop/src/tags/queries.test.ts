import { createRequire } from "node:module";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  execute: vi.fn(),
  executeTransaction: vi.fn(),
}));

vi.mock("~/db", () => ({
  liveQueryClient: { execute: mocks.execute },
  executeTransaction: mocks.executeTransaction,
  useLiveQuery: vi.fn(),
}));

import {
  addItemTags,
  addSessionTags,
  deleteTag,
  loadTagTree,
  moveTag,
  removeSessionTag,
} from "./queries";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

let database: InstanceType<typeof DatabaseSync>;

beforeEach(() => {
  database = new DatabaseSync(":memory:");
  database.exec(`
    CREATE TABLE sessions (id TEXT PRIMARY KEY, owner_user_id TEXT DEFAULT '', deleted_at TEXT);
    CREATE TABLE tags (
      id TEXT PRIMARY KEY, name TEXT, created_at TEXT, updated_at TEXT, deleted_at TEXT
    );
    CREATE TABLE session_tags (
      id TEXT PRIMARY KEY, owner_user_id TEXT, session_id TEXT, tag_id TEXT,
      created_at TEXT, updated_at TEXT, deleted_at TEXT
    );
    CREATE TABLE item_tags (
      item_type TEXT, item_id TEXT, tag_id TEXT,
      PRIMARY KEY (item_type, item_id, tag_id)
    );
    CREATE TABLE folders (id TEXT PRIMARY KEY, default_tags_json TEXT, updated_at TEXT);
    CREATE TABLE app_settings (id TEXT PRIMARY KEY, value_json TEXT, updated_at TEXT);
    CREATE TABLE synced_preferences (id TEXT PRIMARY KEY, value_json TEXT, updated_at TEXT, deleted_at TEXT);
    INSERT INTO sessions (id) VALUES ('a'), ('b');
    INSERT INTO folders VALUES ('f', '["projeto/checkout","ideia"]', '');
  `);
  mocks.execute.mockImplementation(async (sql: string, params: never[] = []) =>
    database.prepare(sql).all(...params),
  );
  mocks.executeTransaction.mockImplementation(
    async (statements: Array<{ sql: string; params: never[] }>) =>
      statements.map(({ sql, params }) =>
        Number(database.prepare(sql).run(...params).changes),
      ),
  );
});

afterEach(() => database.close());

async function tagCounts() {
  return Object.fromEntries(
    (await loadTagTree()).map(({ path, count }) => [path, count]),
  );
}

it("adds a tag again after it was taken off", async () => {
  await addSessionTags("a", ["ideia"]);
  await removeSessionTag("a", "ideia");
  expect(await tagCounts()).toEqual({});
  await addSessionTags("a", ["ideia"]);
  expect(await tagCounts()).toEqual({ ideia: 1 });
});

it("moves a tag into one that exists, with its subtags and folders", async () => {
  await addSessionTags("a", ["projeto/checkout", "loja"]);
  await addSessionTags("b", ["projeto/checkout/pix"]);
  await addItemTags("task", "t", ["projeto/checkout"]);
  await moveTag("projeto/checkout", "loja");

  expect(await tagCounts()).toEqual({ loja: 2, "loja/pix": 1 });
  expect(database.prepare("SELECT tag_id FROM item_tags").all()).toMatchObject([
    { tag_id: "loja" },
  ]);
  expect(
    database.prepare("SELECT default_tags_json AS tags FROM folders").get()
      ?.tags,
  ).toBe('["loja","ideia"]');
});

it("deletes a tag with its subtags and leaves the others", async () => {
  await addSessionTags("a", ["projeto", "projeto/checkout", "projetos"]);
  await deleteTag("projeto");
  expect(await tagCounts()).toEqual({ projetos: 1 });
});

it("moves a tag inside itself without losing what its subtags had", async () => {
  await addSessionTags("a", ["loja", "loja/pix"]);
  await moveTag("loja", "loja/pix");
  expect(await tagCounts()).toEqual({
    loja: 1,
    "loja/pix": 1,
    "loja/pix/pix": 1,
  });
});

it("renames the tag of a note in the trash too", async () => {
  await addSessionTags("a", ["loja"]);
  database.exec("UPDATE sessions SET deleted_at = 'x' WHERE id = 'a'");
  await moveTag("loja", "vendas");
  database.exec("UPDATE sessions SET deleted_at = NULL");
  expect(await tagCounts()).toEqual({ vendas: 1 });
});
