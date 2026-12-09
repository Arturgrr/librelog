import { describe, expect, it } from "vitest";

import { type ActionItem, filterActionItems } from "./queries";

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
    item("other-meeting", { ownerHumanId: "me", sessionId: "session-2" }),
  ];

  it("lists only the user's own open items, soonest due first", () => {
    expect(
      filterActionItems(
        items,
        { status: "open", mine: true, sessionId: "session-1" },
        "me",
      ).map((entry) => entry.id),
    ).toEqual(["mine-soon", "mine-late", "mine-undated"]);
  });

  it("shows no items as mine before the user is known", () => {
    expect(
      filterActionItems(
        items,
        { status: "open", mine: true, sessionId: null },
        null,
      ),
    ).toEqual([]);
  });
});
