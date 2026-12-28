import { expect, it } from "vitest";

import { folderDropTarget } from "./drag";
import { toggleFolderFilter } from "./filter";

it.each([
  ["Work/A", "Personal", "Personal/A"],
  ["Work/A", "", "A"],
  ["Work", "Works", "Works/Work"],
  ["Work/A", "Work", null],
  ["Work", "", null],
  ["Work", "Work", null],
  ["Work", "Work/A/B", null],
  [null, "Work", null],
])("drops %s on %s as %s", (dragged, parent, target) => {
  expect(folderDropTarget(dragged, parent)).toBe(target);
});

it("lets a folder of the filter stand for its subfolders", () => {
  expect(toggleFolderFilter(["Work/A", "Works"], "Work")).toEqual([
    "Works",
    "Work",
  ]);
  expect(toggleFolderFilter(["Works", "Work"], "Work")).toEqual(["Works"]);
});
