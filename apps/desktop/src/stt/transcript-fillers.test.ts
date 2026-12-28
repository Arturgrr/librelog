import { describe, expect, test } from "vitest";

import { isFillerWord, withoutFillerWords } from "./transcript-fillers";

describe("hesitations in a meeting transcript", () => {
  test.each([
    ["en", [" um", "Umm,", "uh...", "erm", "er", "Ah,"]],
    ["pt-BR", ["Hã,", "hmm", "Humm...", "ahn", "ééé"]],
    ["es", ["Ehh,", "em", "mmm"]],
    ["fr-FR", ["euh", "heu,"]],
    ["de", ["Ähm,", "öh"]],
    ["it", ["ehm", "uhm"]],
  ])("hides those of %s with their punctuation", (language, words) => {
    for (const word of words)
      expect(isFillerWord(word, [language]), word).toBe(true);
  });

  test.each([
    ["en", ["umbrella", "err", "hum", "Uh?", "UM", "like"]],
    ["pt-BR", ["um", "Um", "em", "Em", "ah", "er", "eh", "é", "Hã?", "tipo"]],
    ["de", ["um", "er", "Er"]],
    ["it", ["ah", "eh"]],
    ["ja", ["um", "em", "hm"]],
  ])("keeps the words of %s", (language, words) => {
    for (const word of words)
      expect(isFillerWord(word, [language]), word).toBe(false);
  });

  test("keeps a word of any language the person speaks", () => {
    for (const languages of [
      ["en", "pt"],
      ["pt", "es", "en"],
    ]) {
      expect(isFillerWord("um", languages)).toBe(false);
      expect(isFillerWord("em", languages)).toBe(false);
      expect(isFillerWord("umm", languages)).toBe(true);
      expect(isFillerWord("hã", languages)).toBe(true);
    }
  });

  test("keeps a segment that is only hesitations", () => {
    const words = [{ text: "Um," }, { text: "uh" }];
    expect(withoutFillerWords(words, ["en"])).toBe(words);
    expect(
      withoutFillerWords(
        [{ text: "So" }, { text: "um," }, { text: "yes" }],
        ["en"],
      ),
    ).toEqual([{ text: "So" }, { text: "yes" }]);
  });
});
