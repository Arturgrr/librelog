import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

vi.mock("@tauri-apps/plugin-clipboard-manager", () => ({
  readText: vi.fn(),
}));

import { watchCopiedDuring, withCopiedText } from "./copied-during";

describe("copied during dictation", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  test("keeps each new copy once, never what was there before", async () => {
    const values = ["before", "before", "first", "first", "second", "first"];
    let index = 0;
    const read = vi.fn(
      async () => values[Math.min(index++, values.length - 1)],
    );
    const watch = watchCopiedDuring(read, 100);
    await vi.advanceTimersByTimeAsync(600);
    expect(watch.stop()).toEqual(["first", "second"]);
  });

  test("adds the copies after the dictated words", () => {
    expect(withCopiedText("Look at this: ", ["https://example.com"])).toBe(
      "Look at this:\n\nhttps://example.com",
    );
    expect(withCopiedText("Hello", [])).toBe("Hello");
  });
});
