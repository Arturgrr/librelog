import { describe, expect, test } from "vitest";

import { md2json } from "@anlg/editor/markdown";

import {
  attachSummarySources,
  collectSummarySources,
  linkChatCitations,
  stripChatCitations,
  stripSummaryMarkers,
} from "./markers";

describe("linkChatCitations", () => {
  test("numbers each distinct source once and reads its time", () => {
    const { markdown, citations } = linkChatCitations(
      "Ship Friday [m:abc-1@12:34]. Budget [m:abc-1@1:02:03] and again [m:abc-1@12:34]; see [m:xyz].",
    );

    expect(markdown).toBe(
      "Ship Friday [1](#cite-1). Budget [2](#cite-2) and again [1](#cite-1); see [3](#cite-3).",
    );
    expect(citations).toEqual([
      { label: 1, sessionId: "abc-1", ms: 754_000 },
      { label: 2, sessionId: "abc-1", ms: 3_723_000 },
      { label: 3, sessionId: "xyz", ms: null },
    ]);
  });

  test("keeps malformed markers and markers in code as text", () => {
    const text =
      "Odd [m:abc@12:99] [m:@1:00] [m:abc@12:3\n`[m:abc@01:00]`\n```\n[m:abc@01:00]\n```";

    expect(linkChatCitations(text)).toEqual({ markdown: text, citations: [] });
  });
});

test("stripChatCitations removes markers for copied text", () => {
  expect(
    stripChatCitations(
      "Ship Friday [m:abc@12:34][m:def]. Keep `[m:abc@00:01]`",
    ),
  ).toBe("Ship Friday. Keep `[m:abc@00:01]`");
});

test("stripSummaryMarkers hides source ids while the summary streams", () => {
  expect(
    stripSummaryMarkers("- Ship Friday [s1][s2, note]\n- Plain [x1]"),
  ).toBe("- Ship Friday\n- Plain [x1]");
});

describe("attachSummarySources", () => {
  const sources = collectSummarySources(
    [
      {
        segments: [
          {
            id: "s1",
            speaker: "Alice",
            text: "Friday works",
            startMs: 754_000,
          },
        ],
        startedAt: null,
        endedAt: null,
        nowMs: null,
      },
    ],
    true,
  );

  test("turns known ids into source references and drops unknown ones", () => {
    const doc = attachSummarySources(
      md2json("- **Ship** Friday [s1, note][s9]\n\n`[s1]`"),
      sources,
    );

    expect(doc.content?.[0]?.content?.[0]?.content?.[0]?.content).toEqual([
      { type: "text", text: "Ship", marks: [{ type: "bold" }] },
      { type: "text", text: " Friday" },
      {
        type: "sourceRef",
        attrs: {
          source: "transcript",
          startMs: 754_000,
          excerpt: "Alice: Friday works",
        },
      },
      {
        type: "sourceRef",
        attrs: { source: "note", startMs: null, excerpt: null },
      },
    ]);
    expect(doc.content?.[1]?.content).toEqual([
      { type: "text", text: "[s1]", marks: [{ type: "code" }] },
    ]);
  });

  test("leaves a summary without markers unchanged", () => {
    const doc = md2json("# Decisions\n\n- Ship Friday");

    expect(attachSummarySources(doc, sources)).toEqual(doc);
  });
});
