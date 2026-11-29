import { describe, expect, it } from "vitest";

import {
  EMPTY_SELECTION,
  joinedDictationText,
  selectDictation,
} from "./selection";
import type { DictationEntry } from "./store";

const visible = ["e5", "e4", "e3", "e2", "e1"];

describe("history selection", () => {
  it("toggles single rows and selects a shift range from the anchor either way round", () => {
    let selection = selectDictation(
      EMPTY_SELECTION,
      "e4",
      { range: false },
      visible,
    );
    selection = selectDictation(selection, "e2", { range: true }, visible);
    expect(selection.ids).toEqual(["e4", "e3", "e2"]);

    selection = selectDictation(selection, "e5", { range: true }, visible);
    expect(selection.ids).toEqual(["e5", "e4"]);

    selection = selectDictation(selection, "e4", { range: false }, visible);
    expect(selection).toEqual({ ids: ["e5"], anchor: "e4" });
  });

  it("copies the selected texts oldest first, skipping dictations without text", () => {
    const entry = (finalText: string, rawText = finalText) =>
      ({ finalText, rawText }) as DictationEntry;

    expect(
      joinedDictationText([entry("Newest."), entry("", ""), entry("", "raw")]),
    ).toBe("raw\n\nNewest.");
  });
});
