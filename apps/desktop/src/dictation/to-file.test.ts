import { expect, test } from "vitest";

import { dictationFileEntry } from "./to-file";

test("a dictation is written as one timestamped line", () => {
  expect(
    dictationFileEntry("  Buy milk.\n", new Date(2026, 11, 21, 9, 5)),
  ).toBe("[2026-12-21 09:05] Buy milk.\n");
});
