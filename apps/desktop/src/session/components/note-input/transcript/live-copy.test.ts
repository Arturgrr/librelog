import { describe, expect, test } from "vitest";

import { takeTranscriptSince } from "./live-copy";

const words = (...texts: string[]) => texts.map((text) => ({ text }));

describe("takeTranscriptSince", () => {
  test("copies only what was said after the last copy", () => {
    const first = [
      { speaker: "Ana", words: words("Hello", " team") },
      { speaker: "Bo", words: words("Hi", " Ana") },
    ];
    const all = takeTranscriptSince(first, 0);
    expect(all).toEqual({
      text: "Ana: Hello team\n\nBo: Hi Ana",
      wordCount: 4,
    });

    const later = [
      { speaker: "Ana", words: words("Hello", " team") },
      { speaker: "Bo", words: words("Hi", " Ana", " and", " all") },
      { speaker: "Ana", words: words("Let's", " start") },
    ];
    expect(takeTranscriptSince(later, all.wordCount)).toEqual({
      text: "Bo: and all\n\nAna: Let's start",
      wordCount: 8,
    });
    expect(takeTranscriptSince(later, 8).text).toBe("");
  });
});
