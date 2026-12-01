import { describe, expect, it } from "vitest";

import { fillReplacementVariables } from "./replacement-variables";

describe("fillReplacementVariables", () => {
  it("types the date, time, weekday and line breaks a replacement names, and other braces as saved", () => {
    const now = new Date(2026, 10, 30, 14, 5);
    expect(
      fillReplacementVariables(
        [
          { from: "today", to: "{Date} ({weekday})" },
          { from: "stamp", to: "{time}{newline}{name}" },
        ],
        now,
        "en-GB",
      ),
    ).toEqual([
      { from: "today", to: "30/11/2026 (Monday)" },
      { from: "stamp", to: "14:05\n{name}" },
    ]);
  });
});
