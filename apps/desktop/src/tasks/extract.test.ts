import { describe, expect, it } from "vitest";

import { parseExtraction } from "./extract";

import type { SummarySource } from "~/session/citations/markers";

const owners = [
  { humanId: "me-1", name: "Rita Lopes", self: true },
  { humanId: "human-ana", name: "Ana Souza", self: false },
  { humanId: "human-bob", name: "Bob Lee", self: false },
];

const sources = new Map<string, SummarySource>([
  [
    "s4",
    { source: "transcript", startMs: 61_000, excerpt: "Ana: I'll send it" },
  ],
  ["note", { source: "note" }],
]);

describe("parseExtraction", () => {
  it("matches owners to participants, keeps stated dates, finds the source time and drops copied source markers", () => {
    const result = parseExtraction(
      {
        items: [
          {
            text: " Send the deck [s4] ",
            owner: "Ana",
            due: "2026-12-12",
            sources: ["note", "s4"],
          },
          { text: "send the deck.", owner: "Bob Lee", due: null, sources: [] },
          { text: "Book the room", owner: "me", due: "next week", sources: [] },
          {
            text: "Call the vendor",
            owner: "Carla",
            due: "2026-02-30",
            sources: ["s9"],
          },
          { text: "  ", owner: null, due: null, sources: [] },
        ],
        addressed: ["p1", "p7", "p1"],
      },
      owners,
      sources,
      new Set(["p1", "p2"]),
    );

    expect(result.items).toEqual([
      {
        text: "Send the deck",
        ownerName: "Ana Souza",
        ownerHumanId: "human-ana",
        dueAt: "2026-12-12",
        sourceMs: 61_000,
      },
      {
        text: "Book the room",
        ownerName: "Rita Lopes",
        ownerHumanId: "me-1",
        dueAt: "",
        sourceMs: null,
      },
      {
        text: "Call the vendor",
        ownerName: "Carla",
        ownerHumanId: "",
        dueAt: "",
        sourceMs: null,
      },
    ]);
    expect(result.addressed).toEqual(["p1"]);
  });
});
