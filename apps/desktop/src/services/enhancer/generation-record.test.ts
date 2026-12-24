import { describe, expect, it, vi } from "vitest";

import { md2json } from "@anlg/editor/markdown";

import { summaryFreshness, summaryTextHash } from "./generation-record";

vi.mock("~/db", () => ({
  executeTransaction: vi.fn(),
  liveQueryClient: { execute: vi.fn() },
}));

const generated = md2json("# Planning\n\n# Decisions\n\n- Ship on **Friday**");
const record = (transcriptSignature = "t1:v1") =>
  JSON.stringify({
    summaryTextHash: summaryTextHash(generated, "Planning"),
    transcriptSignature,
  });

describe("summaryFreshness", () => {
  it("tells edited text and a changed transcript from renames and formatting", () => {
    const renamedAndRestyled = md2json(
      "# Q3 planning\n\n# Decisions\n\n- Ship on Friday",
    );
    expect(
      summaryFreshness({
        metadataJson: record(),
        document: renamedAndRestyled,
        sessionTitle: "Q3 planning",
        transcriptSignature: "t1:v1",
      }),
    ).toEqual({
      edited: false,
      transcriptChanged: false,
      fallbackModel: null,
    });

    expect(
      summaryFreshness({
        metadataJson: record(),
        document: md2json("# Planning\n\n# Decisions\n\n- Ship on Monday"),
        sessionTitle: "Planning",
        transcriptSignature: "t1:v2",
      }),
    ).toEqual({
      edited: true,
      transcriptChanged: true,
      fallbackModel: null,
    });
  });

  it("does not flag summaries generated before their sources were recorded", () => {
    expect(
      summaryFreshness({
        metadataJson: "{}",
        document: md2json("# Planning\n\n- Something else"),
        sessionTitle: "Planning",
        transcriptSignature: "t1:v2",
      }),
    ).toEqual({
      edited: false,
      transcriptChanged: false,
      fallbackModel: null,
    });
  });
});
