import { describe, expect, it } from "vitest";

import {
  parseTemplateFile,
  serializeTemplateFile,
  TemplateFileError,
  uniqueTemplateTitle,
} from "./files";

describe("template files", () => {
  it("imports an exported template unchanged, without its local id or favorite", () => {
    const draft = parseTemplateFile(
      serializeTemplateFile({
        id: "local-id",
        title: "Weekly sync",
        description: "Team status",
        pinned: true,
        category: "Team",
        targets: ["Engineering"],
        icon: { type: "emoji", value: "📋" },
        sections: [{ title: "Updates", description: "What shipped" }],
      }),
    );

    expect(draft).toEqual({
      title: "Weekly sync",
      description: "Team status",
      category: "Team",
      targets: ["Engineering"],
      icon: { type: "emoji", value: "📋" },
      sections: [{ title: "Updates", description: "What shipped" }],
    });
  });

  it.each([
    ["{", "notJson"],
    ['{"title":"Notes","sections":[]}', "notTemplate"],
    [
      '{"format":"librelog-summary-template","version":1,"title":"x","sections":[{"title":""}]}',
      "notTemplate",
    ],
    [
      '{"format":"librelog-summary-template","version":2,"title":"x","sections":[]}',
      "newerVersion",
    ],
  ])("refuses an invalid file: %s", (text, reason) => {
    expect(() => parseTemplateFile(text)).toThrow(
      expect.objectContaining({ reason }) as TemplateFileError,
    );
  });

  it("numbers an imported title that another template already has", () => {
    expect(
      uniqueTemplateTitle("Weekly sync", ["weekly sync", "Weekly sync (2)"]),
    ).toBe("Weekly sync (3)");
  });
});
