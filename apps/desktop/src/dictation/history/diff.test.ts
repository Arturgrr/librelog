import { describe, expect, it } from "vitest";

import { diffWords, hasChanges } from "./diff";

describe("diffWords", () => {
  it("marks the words removed and added between two texts", () => {
    expect(
      diffWords("um so let's meet tuesday", "So let's meet on Tuesday."),
    ).toEqual([
      { kind: "removed", text: "um so " },
      { kind: "added", text: "So " },
      { kind: "same", text: "let's meet " },
      { kind: "removed", text: "tuesday" },
      { kind: "added", text: "on Tuesday." },
    ]);
  });

  it("finds no change when only the spacing after words differs", () => {
    const parts = diffWords("a  b c", "a b c");
    expect(hasChanges(parts)).toBe(false);
    expect(parts).toEqual([{ kind: "same", text: "a b c" }]);
  });

  it("handles empty sides", () => {
    expect(diffWords("", "new text")).toEqual([
      { kind: "added", text: "new text" },
    ]);
    expect(diffWords("old", "")).toEqual([{ kind: "removed", text: "old" }]);
  });
});
