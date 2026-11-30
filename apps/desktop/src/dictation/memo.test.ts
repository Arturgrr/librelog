import { describe, expect, it, vi } from "vitest";

vi.mock("~/session/queries/creation", () => ({ createSession: vi.fn() }));

import { voiceMemoNote } from "./memo";

describe("voice memo", () => {
  it("titles the note with its first words and keeps each line as a paragraph, without reading Markdown", () => {
    const note = voiceMemoNote(
      "Call the venue about the projector and the extra chairs for Friday's workshop\n\n# not a heading",
    );
    expect(note.title).toBe(
      "Call the venue about the projector and the extra chairs for…",
    );
    expect(note.doc.content).toEqual([
      {
        type: "paragraph",
        content: [
          {
            type: "text",
            text: "Call the venue about the projector and the extra chairs for Friday's workshop",
          },
        ],
      },
      {
        type: "paragraph",
        content: [{ type: "text", text: "# not a heading" }],
      },
    ]);
  });
});
