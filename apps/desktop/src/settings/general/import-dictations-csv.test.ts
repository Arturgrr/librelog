import { describe, expect, it } from "vitest";

import { parseDictationsCsv } from "./import-dictations-csv";

const HEADER =
  "Original Transcript,Enhanced Transcript,Enhancement Model,Timestamp";
const at = "2026-05-01T10:00:00Z";
const voiceInk = async (...rows: string[]) =>
  (await parseDictationsCsv(
    [HEADER, ...rows.map((row) => `${row},,${at}`), ""].join("\n"),
  ))!;

describe("parseDictationsCsv", () => {
  it("reads the quotes VoiceInk doubles in a field it leaves bare", async () => {
    const found = await voiceInk(
      '""hi"" she said ""ok"",""Hi"" she said',
      '"""hi"", she said","say ""hi"", Ana"',
      '""""hi,""',
    );
    expect(found.map((one) => [one.rawText, one.finalText])).toEqual([
      ['"hi" she said "ok"', '"Hi" she said'],
      ['"hi", she said', 'say "hi", Ana'],
      ['""hi', '""hi'],
    ]);
    // As crates/meeting-import names the same row of VoiceInk's store.
    expect(found[0]).toMatchObject({
      id: "csv-f206a2da1aef858e8aa8fa64ead097b6",
      formerId: "csv-746660423d9dfd760e8b4cf765744c12",
    });
    expect(found[1]!.formerId).toBeNull();
  });

  it("leaves the quotes of any other file as they are", async () => {
    const found = await parseDictationsCsv(
      `Original text,Date\nsay ""hi"",${at}`,
    );
    expect(found).toMatchObject([{ rawText: 'say ""hi""', formerId: null }]);
  });

  it("takes what was heard where the enhancement failed", async () => {
    const found = await voiceInk(
      "as heard,Enhancement failed: No API key.",
      "so gehört,VERBESSERUNG fehlgeschlagen: Zeit",
      "tel quel,\u00c9chec de l'am\u00e9lioration\u00a0: d\u00e9lai",
      ",Enhancement failed: No API key.",
    );
    expect(found.map((one) => one.finalText)).toEqual([
      "as heard",
      "so gehört",
      "tel quel",
    ]);
  });
});
