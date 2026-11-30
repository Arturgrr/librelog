import { describe, expect, it } from "vitest";

import {
  CsvImportError,
  DICTIONARY_HEADER,
  mergeDictionary,
  mergeReplacements,
  parseDictionaryCsv,
  parseReplacementsCsv,
  readImportFile,
  renderDictionaryCsv,
  renderReplacementsCsv,
} from "./csv";

const entry = (term: string, ...soundsLike: string[]) => ({ term, soundsLike });

// jsdom's Blob can't read its bytes back.
const file = (bytes: Uint8Array) =>
  Object.assign(new Blob([bytes]), { arrayBuffer: async () => bytes.buffer });

describe("Dictionary CSV", () => {
  it("reads Teams' columns past a header, quotes, blank rows and rows without a term", () => {
    const text =
      "\uFEFFTerm (required),Sounds like,Long form,Definition\r\n" +
      'cappuccino,"capuchin, cap a chino"\r\n' +
      "\r\n" +
      ",orphan spelling\n" +
      '"Dax, Inc.","""the"" boss",,"Says ""hi"""\n' +
      "terms,,too,ignored";
    expect(parseDictionaryCsv(text)).toEqual([
      entry("cappuccino", "capuchin", "cap a chino"),
      entry("Dax, Inc.", '"the" boss'),
      entry("terms"),
    ]);
    expect(parseDictionaryCsv("Rune,roon\nTerm,not a header")).toEqual([
      entry("Rune", "roon"),
      entry("Term", "not a header"),
    ]);
    expect(() => parseDictionaryCsv('Rune,"roon\nOpenCode')).toThrow(
      CsvImportError,
    );
  });

  it("merges into the list: new terms append, listed ones gain spellings, limits skip", () => {
    const long = "x".repeat(65);
    const { entries, summary } = mergeDictionary(
      [entry("Rune", "roon"), entry("OpenCode")],
      [
        entry("  rune ", "roon", "RUNE", "ruin"),
        entry("Cappuccino", "capuchin"),
        entry("cappuccino", "cap a chino"),
        entry("opencode", "open code"),
        entry(long),
        entry(long),
        entry("Helm", long),
      ],
    );
    expect(entries).toEqual([
      entry("Rune", "roon", "ruin"),
      entry("OpenCode", "open code"),
      entry("Cappuccino", "capuchin", "cap a chino"),
      entry("Helm"),
    ]);
    expect(summary).toEqual({
      added: ["Cappuccino", "Helm"],
      updated: ["Rune", "OpenCode"],
      skipped: 2,
    });
  });

  it("exports what it imports back", () => {
    const list = [
      entry("Rune", "roon", "ruin"),
      entry('say "hi"'),
      entry("A, B"),
    ];
    const csv = renderDictionaryCsv(list);
    expect(csv.startsWith(`${DICTIONARY_HEADER}\nRune,"roon, ruin",,\n`)).toBe(
      true,
    );
    expect(parseDictionaryCsv(csv)).toEqual(list);
  });

  it("refuses a file that is too large or not UTF-8", async () => {
    await expect(
      readImportFile(file(new Uint8Array(1024 * 1024 + 1))),
    ).rejects.toMatchObject({ reason: "tooLarge" });
    await expect(
      readImportFile(file(new Uint8Array([0xff, 0xfe, 0x41]))),
    ).rejects.toMatchObject({ reason: "notText" });
  });
});

describe("Replacements CSV", () => {
  it("merges by phrase in any case and round-trips", () => {
    const { replacements, summary } = mergeReplacements(
      [{ from: "my email", to: "me@example.com" }],
      parseReplacementsCsv(
        "When I say,Write\nMY EMAIL,new@example.com\nbrb,be right back\nempty,\n",
      ),
    );
    expect(replacements).toEqual([
      { from: "my email", to: "new@example.com" },
      { from: "brb", to: "be right back" },
    ]);
    expect(summary).toEqual({
      added: ["brb"],
      updated: ["my email"],
      skipped: 1,
    });
    expect(parseReplacementsCsv(renderReplacementsCsv(replacements))).toEqual(
      replacements,
    );
  });

  it("reads a plain list of phrases with their text, keeping commas in the text", () => {
    expect(
      parseReplacementsCsv(
        "brb = be right back\naddress -> 1 Main St, Springfield\nsig\tBest, Ana\nok,okay\n",
      ),
    ).toEqual([
      { from: "brb", to: "be right back" },
      { from: "address", to: "1 Main St, Springfield" },
      { from: "sig", to: "Best, Ana" },
      { from: "ok", to: "okay" },
    ]);
    const exported = [{ from: "a -> b", to: "arrow" }];
    expect(parseReplacementsCsv(renderReplacementsCsv(exported))).toEqual(
      exported,
    );
  });
});
