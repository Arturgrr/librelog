import { expect, it } from "vitest";

import { folderForTag, folderInTheWay, movedFolders } from "./names";

const folders = ["Ação", "Client Work", "Client Work/ACME", "project"];

it.each([
  ["#client-work", "Client Work"],
  ["client-work/acme", "Client Work/ACME"],
  ["client-work/Beta/2026", "Client Work/Beta/2026"],
  ["#ação", "Ação"],
  ["acao", "acao"],
  ["project/checkout", "project/checkout"],
  ["#", null],
  ["..", null],
])("puts #%s in the folder %s", (tag, folder) => {
  expect(folderForTag(folders, tag)).toBe(folder);
});

it("sees the folder already where another would go, whatever its case", () => {
  expect(folderInTheWay(folders, "x", "PROJECT")).toBe("project");
  expect(folderInTheWay(folders, "project", "Project")).toBeNull();
  expect(folderInTheWay(folders, "x", "Project/x")).toBeNull();
});

it("follows a folder that moved, joined another or is gone", () => {
  const paths = ["Work", "Work/A", "Works", "Old/A"];
  expect(movedFolders(paths, "Work", "Old")).toEqual(["Old", "Old/A", "Works"]);
  expect(movedFolders(paths, "Work", null)).toEqual(["Works", "Old/A"]);
});
