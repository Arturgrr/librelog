import { describe, expect, test } from "vitest";

import { isFillerWord, withoutFillerWords } from "./transcript-fillers";

describe("hesitations in a meeting transcript", () => {
  test("hides held and plain hesitations with their punctuation", () => {
    for (const word of [" um", "Umm,", "uh...", "Hã,", "hmm", "euh", "erm"])
      expect(isFillerWord(word), word).toBe(true);
  });

  test("keeps words, questions and shouting", () => {
    for (const word of ["umbrella", "é", "err", "Hã?", "UM", "tipo", "like"])
      expect(isFillerWord(word), word).toBe(false);
  });

  test("keeps a segment that is only hesitations", () => {
    const words = [{ text: "Um," }, { text: "hmm" }];
    expect(withoutFillerWords(words)).toBe(words);
    expect(
      withoutFillerWords([{ text: "So" }, { text: "um," }, { text: "yes" }]),
    ).toEqual([{ text: "So" }, { text: "yes" }]);
  });
});
