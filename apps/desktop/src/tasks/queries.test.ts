import { describe, expect, it } from "vitest";

import {
  type ActionItem,
  filterActionItems,
  groupActionItems,
} from "./queries";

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
