import { expect, it, vi } from "vitest";

vi.mock("@anlg/plugin-annotate", () => ({ commands: {} }));
vi.mock("@anlg/plugin-capture", () => ({ commands: {}, events: {} }));
vi.mock("./editor-window", () => ({ CAPTURE_EDITED_EVENT: "edited" }));
vi.mock("./lifecycle", () => ({ unwrap: vi.fn() }));

import { mergeCaptures } from "./library";

it("lists captures and annotations together, newest first", () => {
  const items = mergeCaptures(
    [
      { id: "old", createdMs: 1 },
      { id: "new", createdMs: 3 },
    ] as never,
    [{ id: "note", createdAtMs: 2 }] as never,
  );
  expect(items.map(({ kind, id }) => [kind, id])).toEqual([
    ["capture", "new"],
    ["annotation", "note"],
    ["capture", "old"],
  ]);
});
