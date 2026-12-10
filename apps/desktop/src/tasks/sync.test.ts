import { describe, expect, it } from "vitest";

import { planActionItemSync, type StoredActionItem } from "./sync";

function extracted(text: string) {
  return { text, ownerName: "", ownerHumanId: "", dueAt: "", sourceMs: null };
}

function stored(
  id: string,
  text: string,
  overrides: Partial<StoredActionItem> = {},
): StoredActionItem {
  return {
    id,
    status: "todo",
    text,
    extractedText: text,
    edited: false,
    deleted: false,
    ...overrides,
  };
}

describe("planActionItemSync", () => {
  it("regenerating a summary neither duplicates items nor loses done states, edits or deletions", () => {
    const plan = planActionItemSync(
      [
        stored("done", "Send the deck", { status: "done" }),
        stored("edited", "Book a bigger room", {
          extractedText: "Book the room",
          edited: true,
        }),
        stored("deleted", "Order pizza", { deleted: true }),
        stored("stale", "Call the vendor"),
        stored("finished-stale", "Fix the build", { status: "done" }),
      ],
      [
        extracted("send the deck."),
        extracted("Book the room"),
        extracted("Order pizza"),
        extracted("Write the launch post"),
      ],
    );

    expect(plan.update).toEqual([
      { id: "done", item: extracted("send the deck."), order: 0 },
    ]);
    expect(plan.insert).toEqual([
      { item: extracted("Write the launch post"), order: 3 },
    ]);
    expect(plan.remove).toEqual(["stale"]);
  });
});
