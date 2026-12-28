import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ executeTransaction: vi.fn() }));

vi.mock("~/db", () => ({
  executeTransaction: mocks.executeTransaction,
  liveQueryClient: { execute: vi.fn() },
  useLiveQuery: () => ({ data: [] }),
}));
vi.mock("~/session/folder-catalog", () => ({ ensureFolderCatalog: vi.fn() }));

import {
  type ActionItem,
  filterActionItems,
  groupActionItems,
  moveActionItem,
} from "./queries";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

function item(id: string, overrides: Partial<ActionItem> = {}): ActionItem {
  return {
    id,
    sessionId: "session-1",
    sessionTitle: "Sync",
    sessionDate: "2026-12-01T10:00:00.000Z",
    text: id,
    done: false,
    dueAt: "",
    ownerHumanId: "",
    ownerName: "",
    sourceMs: null,
    folders: [],
    noteFolders: [],
    movable: false,
    ...overrides,
  };
}

describe("filterActionItems", () => {
  const items = [
    item("mine-undated", { ownerHumanId: "me" }),
    item("mine-late", { ownerHumanId: "me", dueAt: "2026-12-20" }),
    item("mine-soon", { ownerHumanId: "me", dueAt: "2026-12-10" }),
    item("named-like-me", { ownerName: "me" }),
    item("mine-done", { ownerHumanId: "me", done: true }),
  ];

  it("lists only the user's own open items, soonest due first", () => {
    expect(
      filterActionItems(items, { status: "open", mine: true }, "me").map(
        (entry) => entry.id,
      ),
    ).toEqual(["mine-soon", "mine-late", "mine-undated"]);
  });

  it("shows no items as mine before the user is known", () => {
    expect(
      filterActionItems(items, { status: "open", mine: true }, null),
    ).toEqual([]);
  });

  it("finds the tasks of a folder and its subfolders, with a note or without", () => {
    const filed = [
      item("in the folder, with no note", {
        sessionId: "",
        folders: ["Client"],
      }),
      item("in a subfolder", { sessionId: "", folders: ["Client/Aurora"] }),
      item("in a note of the folder", { noteFolders: ["Team", "Client"] }),
      item("in a folder with a longer name", { folders: ["Clients"] }),
      item("in none"),
    ];
    const found = (folders: string[]) =>
      filterActionItems(filed, { status: "open", mine: false, folders }, null)
        .map((entry) => entry.id)
        .sort();

    expect(found(["Client"])).toEqual([
      "in a note of the folder",
      "in a subfolder",
      "in the folder, with no note",
    ]);
    expect(found(["Client/Aurora", "Clients"])).toEqual([
      "in a folder with a longer name",
      "in a subfolder",
    ]);
    expect(found([])).toHaveLength(filed.length);
  });
});

it("groups a task under each of its folders, and those with none at the end", () => {
  const groups = groupActionItems(
    [
      item("unfiled"),
      item("both", { folders: ["Team"], noteFolders: ["Client/Aurora"] }),
      item("client", { noteFolders: ["Client"] }),
    ],
    "folder",
    "2026-12-01",
  );
  expect(
    groups.map(({ key, items }) => [key, items.map(({ id }) => id)]),
  ).toEqual([
    ["Client", ["client"]],
    ["Client/Aurora", ["both"]],
    ["Team", ["both"]],
    ["", ["unfiled"]],
  ]);
});

it("moving a task leaves the folders beside the one it moves from", async () => {
  const database = new DatabaseSync(":memory:");
  database.exec(`
    CREATE TABLE action_items (id TEXT, session_id TEXT, source_type TEXT, updated_at TEXT);
    CREATE TABLE item_folders (item_type TEXT, item_id TEXT, folder_path TEXT);
    INSERT INTO action_items VALUES ('t', '', 'user', '');
    INSERT INTO item_folders VALUES ('task', 't', 'Home'), ('task', 't', 'Work');
  `);
  mocks.executeTransaction.mockImplementation(
    async (statements: { sql: string; params: never[] }[]) =>
      statements.map(({ sql, params }) =>
        Number(database.prepare(sql).run(...params).changes),
      ),
  );
  await moveActionItem(
    "t",
    { type: "folder", path: "Home" },
    { type: "folder", path: "Plans" },
  );
  expect(
    database
      .prepare("SELECT folder_path FROM item_folders ORDER BY folder_path")
      .all()
      .map((row) => row.folder_path),
  ).toEqual(["Plans", "Work"]);
});
