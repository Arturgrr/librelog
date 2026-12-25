import { describe, expect, it } from "vitest";

import { checkQuote } from "./quote-check";

const said =
  "so um I think the launch is moving to May 12 because, uh, the client Núñez asked for two more weeks and then we talked about lunch";
const meeting = {
  rawMarkdown: "- Budget: 40k approved by Ana",
  enhancedNotes: [{ markdown: "The team agreed to hire two designers." }],
  transcripts: [
    {
      memo: "",
      started_at: 5_000,
      words: said
        .split(" ")
        .map((text, index) => ({ text, start_ms: index * 100 })),
    },
  ],
} as unknown as Parameters<typeof checkQuote>[1];

describe("checkQuote", () => {
  it.each([
    [
      "the launch is moving to May 12 because the client Nunez asked",
      { check: "found", quoteMs: 400 },
    ],
    // One word transcribed or copied slightly wrong.
    [
      "the lanch is moving to may 12 because the clients asked",
      { check: "found", quoteMs: 400 },
    ],
    ["Budget: 40k approved by Ana", { check: "found", quoteMs: undefined }],
    ["agreed to hire two designers", { check: "summary_only" }],
    ["", { check: "summary_only" }],
    // The same sentence with another date is another fact.
    [
      "the launch is moving to May 15 because the client",
      { check: "not_found" },
    ],
    [
      "two weeks for the client and then more lunch talk",
      { check: "not_found" },
    ],
    ["moving to June", { check: "not_found" }],
  ])("checks %j", (quote, expected) => {
    expect(checkQuote(quote, meeting)).toEqual(expected);
  });
});
