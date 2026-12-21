import { describe, expect, it } from "vitest";

import { rememberInsertion, UNDO_WINDOW_MS, undoableInsertion } from "./undo";

describe("undoableInsertion", () => {
  it("offers the last dictation typed, for a while", () => {
    rememberInsertion(" Hello world", 1_000);
    expect(undoableInsertion(2_000)).toBe(" Hello world");
    expect(undoableInsertion(1_000 + UNDO_WINDOW_MS + 1)).toBeNull();
  });

  it("forgets it after a voice edit", () => {
    rememberInsertion("Hello", 1_000);
    rememberInsertion(null, 2_000);
    expect(undoableInsertion(2_000)).toBeNull();
  });
});
