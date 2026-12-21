import { describe, expect, it } from "vitest";

import type { LiveTranscriptSegment } from "@anlg/plugin-transcription";

import {
  findWordRadarTerms,
  parseWordRadarTerms,
  WORD_RADAR_COOLDOWN_MS,
  WordRadar,
  wordRadarTermsFromText,
} from "./word-radar";

function segment(
  id: string,
  text: string,
  channel: LiveTranscriptSegment["key"]["channel"] = "RemoteParty",
): LiveTranscriptSegment {
  return { id, key: { channel }, start_ms: 0, end_ms: 0, text, words: [] };
}

describe("parseWordRadarTerms", () => {
  it("keeps trimmed, distinct terms and ignores anything else", () => {
    expect(
      parseWordRadarTerms(JSON.stringify([" Ana ", "ana", "", 3, "Q3 budget"])),
    ).toEqual(["Ana", "Q3 budget"]);
    expect(parseWordRadarTerms("not json")).toEqual([]);
    expect(parseWordRadarTerms("{}")).toEqual([]);
  });

  it("reads comma- or line-separated text", () => {
    expect(wordRadarTermsFromText("Ana, budget\nJoão,,")).toEqual([
      "Ana",
      "budget",
      "João",
    ]);
  });
});

describe("findWordRadarTerms", () => {
  it("matches whole words, ignoring case and accents", () => {
    expect(findWordRadarTerms("Joao, can you check?", ["João"])).toEqual([
      "João",
    ]);
    expect(findWordRadarTerms("Anastasia joined", ["Ana"])).toEqual([]);
  });

  it("matches phrases as consecutive words", () => {
    const terms = ["Q3 budget", "launch date"];
    expect(findWordRadarTerms("the q3 budget is late", terms)).toEqual([
      "Q3 budget",
    ]);
    expect(findWordRadarTerms("launch the date", terms)).toEqual([]);
  });
});

describe("WordRadar", () => {
  it("reports the other side only, once per segment", () => {
    const radar = new WordRadar();
    const terms = ["Ana"];
    expect(
      radar.scan("s1", [segment("mine", "I'm Ana", "DirectMic")], terms, 0),
    ).toEqual([]);
    expect(radar.scan("s1", [segment("a", "Ana?")], terms, 0)).toEqual([
      { term: "Ana", text: "Ana?" },
    ]);
    expect(radar.scan("s1", [segment("a", "Ana? Are you")], terms, 1)).toEqual(
      [],
    );
  });

  it("waits out the cooldown before the same word again", () => {
    const radar = new WordRadar();
    const terms = ["Ana"];
    radar.scan("s1", [segment("a", "Ana")], terms, 0);
    expect(radar.scan("s1", [segment("b", "Ana")], terms, 1000)).toEqual([]);
    expect(
      radar.scan("s1", [segment("c", "Ana")], terms, WORD_RADAR_COOLDOWN_MS),
    ).toHaveLength(1);
  });

  it("starts over for a new meeting", () => {
    const radar = new WordRadar();
    radar.scan("s1", [segment("a", "Ana")], ["Ana"], 0);
    expect(radar.scan("s2", [segment("a", "Ana")], ["Ana"], 1)).toHaveLength(1);
  });
});
