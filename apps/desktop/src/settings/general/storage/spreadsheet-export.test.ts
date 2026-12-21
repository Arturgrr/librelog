import { describe, expect, it } from "vitest";

import { renderCsv } from "./spreadsheet-export";

describe("renderCsv", () => {
  it("quotes separators and neutralizes spreadsheet formulas", () => {
    expect(
      renderCsv(
        ["title", "note"],
        [
          { title: 'Plan, "v2"', note: "=SUM(A1)" },
          { title: "Line\nbreak", note: null },
        ],
      ),
    ).toBe('title,note\r\n"Plan, ""v2""",\'=SUM(A1)\r\n"Line\nbreak",\r\n');
  });
});
