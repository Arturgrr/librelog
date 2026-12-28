import { describe, expect, it } from "vitest";

import { parseFolderList, sidebarItemFolders } from "./item-fields";

describe("parseFolderList", () => {
  it("trims, dedupes, and sorts JSON folder names", () => {
    expect(
      parseFolderList(JSON.stringify(["prep", " launch", "prep"])),
    ).toEqual(["launch", "prep"]);
  });

  it("keeps commas that belong to a folder name", () => {
    expect(parseFolderList(JSON.stringify(["launch, prep", "design"]))).toEqual(
      ["design", "launch, prep"],
    );
  });

  it("returns no folders for empty or invalid input", () => {
    expect(parseFolderList(null)).toEqual([]);
    expect(parseFolderList("")).toEqual([]);
    expect(parseFolderList("not-json")).toEqual([]);
    expect(parseFolderList(JSON.stringify({ name: "launch" }))).toEqual([]);
  });
});

it("lists the note's main folder before the others", () => {
  expect(
    sidebarItemFolders({ folder_id: "Work", extra_folder_ids: ["Client"] }),
  ).toEqual(["Work", "Client"]);
  expect(
    sidebarItemFolders({ folder_id: "", extra_folder_ids: ["Client"] }),
  ).toEqual(["Client"]);
  expect(sidebarItemFolders({})).toEqual([]);
});
