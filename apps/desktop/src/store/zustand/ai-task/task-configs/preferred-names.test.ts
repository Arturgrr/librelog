import { describe, expect, it } from "vitest";

import {
  appendPreferredNamesGuidance,
  formatPreferredNamesGuidance,
} from "./preferred-names";

describe("preferred names guidance", () => {
  it("omits empty dictionary lists", () => {
    expect(formatPreferredNamesGuidance([])).toBe("");
    expect(appendPreferredNamesGuidance("Base prompt", [])).toBe("Base prompt");
  });

  it("appends preferred names with their misheard spellings after the rendered prompt", () => {
    expect(
      appendPreferredNamesGuidance("Base prompt", [
        { term: "Librelog", soundsLike: [] },
        { term: "Arturgrr", soundsLike: ["arthur gr", "artur"] },
        { term: "librelog", soundsLike: [] },
      ]),
    ).toBe(
      `Base prompt

# Preferred Names

Use these names and terms exactly when they appear, even if the transcript or notes spell them differently:
- Librelog
- Arturgrr (may be transcribed as arthur gr, artur)`,
    );
  });
});
