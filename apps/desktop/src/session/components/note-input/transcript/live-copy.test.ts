import { describe, expect, test } from "vitest";

import { takeTranscriptSince } from "./live-copy";

const words = (...said: [string, number][]) =>
  said.map(([text, start_ms]) => ({ text, start_ms, end_ms: start_ms + 100 }));

describe("takeTranscriptSince", () => {
  test("copies only what was said after the last copy", () => {
    const first = [
      { speaker: "Ana", words: words(["Hello", 0], [" team", 200]) },
      { speaker: "Bo", words: words(["Hi", 1000], [" Ana", 1200]) },
    ];
    const all = takeTranscriptSince(first, new Set());
    expect(all.text).toBe("Ana: Hello team\n\nBo: Hi Ana");

    const later = [
      { speaker: "Ana", words: words(["Hello", 0], [" team", 200]) },
      {
        speaker: "Bo",
        words: words(["Hi", 1000], [" Ana", 1200], [" and", 1400]),
      },
      { speaker: "Ana", words: words(["Let's", 2000], [" start", 2200]) },
    ];
    const next = takeTranscriptSince(later, all.copied);
    expect(next.text).toBe("Bo: and\n\nAna: Let's start");
    expect(takeTranscriptSince(later, next.copied).text).toBe("");
  });

  test("copies a final from the other channel that lands before words already copied, once", () => {
    const first = [
      { speaker: "Ana", words: words(["Hello", 0]) },
      { speaker: "Bo", words: words(["Ready", 2000]) },
    ];
    const copied = takeTranscriptSince(first, new Set()).copied;

    const later = [
      { speaker: "Ana", words: words(["Hello", 0]) },
      { speaker: "Cy", words: words(["Morning", 1000]) },
      { speaker: "Bo", words: words(["Ready", 2000]) },
    ];
    expect(takeTranscriptSince(later, copied).text).toBe("Cy: Morning");
  });
});
