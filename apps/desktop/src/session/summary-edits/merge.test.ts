import { describe, expect, it } from "vitest";

import { json2md, md2json } from "@anlg/editor/markdown";
import type { JSONContent } from "@anlg/editor/note";

import { keepUnchangedBlocks, undoChange } from "./merge";

const BEFORE =
  "# Launch\n\nWe talked about the date.\n\n- Ship on Friday\n- Budget is open\n- Ana owns the page";
const AFTER = "# Launch\n\n- Ship on Friday, says Ana\n- Budget is open";

function undo(current: string, before = BEFORE, after = AFTER) {
  const result = undoChange({
    before: md2json(before),
    after: md2json(after),
    current: md2json(current),
  });
  return { ...result, document: json2md(result.document).trim() };
}

describe("undoChange", () => {
  it("brings the summary back exactly when nobody touched it", () => {
    expect(undo(AFTER)).toEqual({
      document: json2md(md2json(BEFORE)).trim(),
      keptEdits: false,
      changed: true,
    });
  });

  it("keeps what someone wrote after the change", () => {
    const { document, keptEdits } = undo(
      "# Launch\n\n- Ship on Friday, says Ana\n- Budget is open\n- Call the printer\n\nMy own closing thought.",
    );
    expect(document).toContain("We talked about the date.");
    expect(document).toContain("Ship on Friday\n");
    expect(document).not.toContain("says Ana");
    expect(document).toContain("Call the printer");
    expect(document).toContain("My own closing thought.");
    expect(keptEdits).toBe(false);
  });

  it("never replaces a line someone rewrote", () => {
    const { document, keptEdits } = undo(
      "# Launch\n\n- Ship on Thursday, I decided\n- Budget is open",
    );
    expect(document).toContain("Ship on Thursday, I decided");
    expect(document).not.toContain("Ship on Friday");
    expect(document).toContain("We talked about the date.");
    expect(keptEdits).toBe(true);
  });

  it("says when there is nothing left to undo", () => {
    expect(undo(BEFORE).changed).toBe(false);
  });
});

describe("keepUnchangedBlocks", () => {
  it("keeps the sources of the points a rewrite left alone", () => {
    const before = md2json("# Launch\n\n- Ship on Friday\n- Budget is open");
    const item = before.content![1].content![1].content![0];
    item.content!.push({ type: "sourceRef", attrs: { startMs: 4000 } });

    const merged = keepUnchangedBlocks(
      before,
      md2json("# Launch\n\n- Ship on Monday\n- Budget is open"),
    );
    const items = merged.content![1].content as JSONContent[];
    expect(json2md(merged)).toContain("Ship on Monday");
    expect(items[1].content![0].content!.slice(-1)[0].type).toBe("sourceRef");
  });
});
