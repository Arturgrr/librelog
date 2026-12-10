import { describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  extractActionItems: vi.fn(),
  saveExtractedActionItems: vi.fn(),
}));

vi.mock("~/db", () => ({
  liveQueryClient: {
    execute: vi.fn(async (sql: string) =>
      sql.includes("FROM sessions")
        ? [{ owner_user_id: "me", date: "2026-07-03", self_name: "Rita" }]
        : [],
    ),
  },
}));

vi.mock("~/session/follow-up/queries", () => ({
  loadPreviousMeetingContext: vi.fn(async () => null),
}));

vi.mock("./extract", () => ({
  extractActionItems: mocks.extractActionItems,
}));

vi.mock("./sync", () => ({
  saveExtractedActionItems: mocks.saveExtractedActionItems,
}));

import { extractSessionActionItems } from "./run";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

describe("extractSessionActionItems", () => {
  it("does not let a stale run overwrite the items of a regenerated summary", async () => {
    const first = deferred<{ items: unknown[]; addressed: string[] }>();
    const second = deferred<{ items: unknown[]; addressed: string[] }>();
    mocks.extractActionItems
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const run = (summary: string) =>
      extractSessionActionItems({
        model: {} as never,
        sessionId: "session-1",
        summary,
        sources: new Map(),
      });

    const stale = run("old summary");
    await vi.waitFor(() =>
      expect(mocks.extractActionItems).toHaveBeenCalledTimes(1),
    );
    const latest = run("new summary");
    await vi.waitFor(() =>
      expect(mocks.extractActionItems).toHaveBeenCalledTimes(2),
    );
    second.resolve({ items: [{ text: "New item" }], addressed: [] });
    await latest;
    first.resolve({ items: [{ text: "Old item" }], addressed: [] });
    await stale;

    expect(mocks.saveExtractedActionItems.mock.calls).toEqual([
      [
        {
          sessionId: "session-1",
          items: [{ text: "New item" }],
          addressedPreviousIds: [],
        },
      ],
    ]);
  });
});
