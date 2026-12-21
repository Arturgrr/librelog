import { describe, expect, test } from "vitest";

import { buildShareCardSvg } from "./share-card";

describe("buildShareCardSvg", () => {
  const card = buildShareCardSvg({
    title: "My <insights> & more",
    subtitle: "All time",
    sections: [
      {
        heading: "Meetings",
        metrics: [{ label: "Conversations", value: "12" }],
      },
      {
        heading: "Dictation",
        metrics: [{ label: "Words", value: "3,400" }],
      },
    ],
    footer: "Librelog",
  });

  test("is a standalone SVG with every figure", () => {
    expect(card.startsWith("<svg xmlns=")).toBe(true);
    for (const value of ["12", "Conversations", "3,400", "MEETINGS"]) {
      expect(card).toContain(value);
    }
  });

  test("escapes text so translations cannot break the markup", () => {
    expect(card).toContain("My &lt;insights&gt; &amp; more");
    expect(card).not.toContain("<insights>");
    expect(
      new DOMParser()
        .parseFromString(card, "image/svg+xml")
        .getElementsByTagName("parsererror"),
    ).toHaveLength(0);
  });
});
