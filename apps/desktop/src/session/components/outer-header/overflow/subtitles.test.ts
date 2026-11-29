import { describe, expect, it } from "vitest";

import { renderSubtitles, subtitleTime } from "./subtitles";

function words(text: string, start: number, msPerWord: number) {
  return text.split(" ").map((word, index) => ({
    text: index === 0 ? word : ` ${word}`,
    start_ms: start + index * msPerWord,
    end_ms: start + (index + 1) * msPerWord,
  }));
}

describe("subtitle export", () => {
  it("formats timestamps past an hour with each format's separator", () => {
    expect(subtitleTime(3_723_004, ",")).toBe("01:02:03,004");
    expect(subtitleTime(360_000_000, ".")).toBe("100:00:00.000");
  });

  it("writes one numbered SRT cue and one WebVTT voice cue per short turn", () => {
    const segments = [
      {
        speaker: "Ana",
        text: "Hello there.",
        start_ms: 1_000,
        end_ms: 2_500,
        words: words("Hello there.", 1_000, 750),
      },
      {
        speaker: "Bo <guest>",
        text: "Q&A --> later",
        start_ms: 3_000,
        end_ms: 4_000,
      },
    ];

    expect(renderSubtitles(segments, "srt")).toBe(
      "1\n00:00:01,000 --> 00:00:02,500\nAna: Hello there.\n\n" +
        "2\n00:00:03,000 --> 00:00:04,000\nBo <guest>: Q&A -> later\n\n",
    );
    expect(renderSubtitles(segments, "vtt")).toBe(
      "WEBVTT\n\n" +
        "00:00:01.000 --> 00:00:02.500\n<v Ana>Hello there.\n\n" +
        "00:00:03.000 --> 00:00:04.000\n<v Bo &lt;guest&gt;>Q&amp;A -&gt; later\n\n",
    );
    expect(renderSubtitles(segments, "srt", { speakers: false })).toContain(
      "\nHello there.\n",
    );
  });

  it("splits a long turn at sentence ends into cues of at most 7 seconds and two lines", () => {
    const text =
      "We shipped the release on Monday. Then the team fixed two bugs in the importer. Next week we plan the roadmap together.";
    const srt = renderSubtitles(
      [
        {
          speaker: null,
          text,
          start_ms: 0,
          end_ms: 21_000,
          words: words(text, 0, 700),
        },
      ],
      "srt",
    );

    const cues = srt.trim().split("\n\n");
    expect(cues.map((cue) => cue.split("\n").slice(2).join(" "))).toEqual([
      "We shipped the release on Monday.",
      "Then the team fixed two bugs in the importer.",
      "Next week we plan the roadmap together.",
    ]);
    for (const cue of cues) {
      const [, timing, ...lines] = cue.split("\n");
      const [start, end] = timing.split(" --> ").map((time) => {
        const [h, m, s] = time.replace(",", ".").split(":").map(Number);
        return (h * 3600 + m * 60 + s) * 1000;
      });
      expect(end - start).toBeLessThanOrEqual(7_000);
      expect(lines.length).toBeLessThanOrEqual(2);
      expect(lines.every((line) => line.length <= 42)).toBe(true);
    }
  });
});
