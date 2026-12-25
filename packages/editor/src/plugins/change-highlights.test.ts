import { describe, expect, it } from "vitest";

import { md2json } from "../markdown";
import { schema } from "../note/schema";
import { changedRanges } from "./change-highlights";

const doc = (markdown: string) => schema.nodeFromJSON(md2json(markdown));

function highlighted(current: string, before: string, after: string) {
  const currentDoc = doc(current);
  return changedRanges(currentDoc, doc(before), doc(after)).map(
    ({ from, to }) => currentDoc.textBetween(from, to),
  );
}

describe("changedRanges", () => {
  it("highlights the change and not what was typed after it", () => {
    const before = "# Launch\n\n- Ship on Friday with Ana\n- Budget is open";
    const after =
      "# Launch\n\n- Ship on Monday with Ana\n- Budget is open\n- Ana calls the client";
    const current =
      "# Launch\n\n- Ship on Monday with Ana\n- Budget is open, I think\n- Ana calls the client";

    expect(highlighted(after, before, after)).toEqual([
      "Monday",
      "Ana calls the client",
    ]);
    expect(highlighted(current, before, after)).toEqual([
      "Monday",
      "Ana calls the client",
    ]);
  });
});
