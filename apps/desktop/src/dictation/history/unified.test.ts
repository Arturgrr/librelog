import { describe, expect, test, vi } from "vitest";

vi.mock("@anlg/plugin-annotate", () => ({ commands: {} }));

import type { DictationEntry } from "./store";
import { type AnnotationEntry, mergeHistory } from "./unified";

function dictation(
  id: string,
  createdAt: string,
  pinned = false,
): DictationEntry {
  return {
    id,
    createdAt,
    durationMs: 1000,
    targetAppName: null,
    targetAppId: null,
    provider: null,
    model: null,
    language: null,
    rawText: id,
    finalText: id,
    inserted: true,
    audioPath: null,
    transcribedAt: null,
    versions: [],
    raw: false,
    cancelled: false,
    pinned,
    transcribeMs: null,
    refineMs: null,
  };
}

function annotation(
  id: string,
  createdAt: string,
  narration = "",
): AnnotationEntry {
  return {
    id,
    dir: `/annotations/${id}`,
    createdAtMs: Date.parse(createdAt),
    durationMs: 2000,
    narration,
    summary: "",
    contactSheet: `/annotations/${id}/contact-sheet.png`,
  };
}

const ids = (items: ReturnType<typeof mergeHistory>) =>
  items.map((item) => item.entry.id);

describe("mergeHistory", () => {
  const dictations = [
    dictation("pinned", "2026-01-01T00:00:00Z", true),
    dictation("d3", "2026-03-03T00:00:00Z"),
    dictation("d1", "2026-03-01T00:00:00Z"),
  ];
  const annotations = [
    annotation("a4", "2026-03-04T00:00:00Z", "move the logo"),
    annotation("a2", "2026-03-02T00:00:00Z"),
    annotation("a0", "2026-02-01T00:00:00Z"),
  ];

  test("interleaves by time with pinned dictations first", () => {
    expect(
      ids(
        mergeHistory({
          dictations,
          annotations,
          hasMoreDictations: false,
          filter: "all",
          search: "",
        }),
      ),
    ).toEqual(["pinned", "a4", "d3", "a2", "d1", "a0"]);
  });

  test("holds back annotations older than the dictations page", () => {
    expect(
      ids(
        mergeHistory({
          dictations,
          annotations,
          hasMoreDictations: true,
          filter: "all",
          search: "",
        }),
      ),
    ).toEqual(["pinned", "a4", "d3", "a2", "d1"]);
  });

  test("filters by kind and searches annotations", () => {
    const base = { dictations, annotations, hasMoreDictations: true };
    expect(
      ids(mergeHistory({ ...base, filter: "annotations", search: "" })),
    ).toEqual(["a4", "a2", "a0"]);
    expect(
      ids(mergeHistory({ ...base, filter: "dictations", search: "" })),
    ).toEqual(["pinned", "d3", "d1"]);
    expect(
      ids(mergeHistory({ ...base, filter: "annotations", search: "LOGO" })),
    ).toEqual(["a4"]);
  });
});
