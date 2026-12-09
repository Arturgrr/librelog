import { beforeEach, describe, expect, it, vi } from "vitest";

import { buildSemanticSearchTool } from "./semantic-search";

const hoisted = vi.hoisted(() => ({
  enabled: true,
  searchByMeaning: vi.fn(),
}));

vi.mock("~/search/semantic", () => ({
  isSemanticSearchEnabled: async () => hoisted.enabled,
  searchByMeaning: hoisted.searchByMeaning,
}));

function meeting(id: string, score: number) {
  return {
    id,
    title: `Meeting ${id}`,
    kind: "meeting",
    status: "done",
    created_at: "2026-12-01T10:00:00Z",
    updated_at: "2026-12-01T11:00:00Z",
    started_at: "2026-12-01T10:00:00Z",
    ended_at: "2026-12-01T11:00:00Z",
    series_id: "",
    folder_path: null,
    score,
    passages: [
      { source: "transcript", start_ms: 120_000, excerpt: "budget", score },
    ],
  };
}

const index = { indexed_meetings: 3, total_meetings: 4 };

describe("semantic search chat tool", () => {
  beforeEach(() => {
    hoisted.enabled = true;
    hoisted.searchByMeaning.mockReset();
  });

  it("says search by meaning is off instead of searching", async () => {
    hoisted.enabled = false;
    const tool = buildSemanticSearchTool({} as never);

    const output = await (tool as any).execute({ query: "budget" });

    expect(output.status).toBe("unavailable");
    expect(output.results).toEqual([]);
  });

  it("searches each mentioned folder and keeps each meeting once, best first", async () => {
    hoisted.searchByMeaning.mockImplementation(
      async ({ folder_path }: { folder_path: string }) => ({
        meetings:
          folder_path === "Work"
            ? [meeting("a", 0.81), meeting("b", 0.9)]
            : [meeting("b", 0.9), meeting("c", 0.85)],
        index,
      }),
    );
    const tool = buildSemanticSearchTool({} as never);

    const output = await (tool as any).execute(
      { query: "budget" },
      {
        experimental_context: {
          currentSessionId: undefined,
          mentionedFolderPaths: ["Work", "Clients"],
        },
      },
    );

    expect(
      output.results.map((result: { meeting_id: string }) => result.meeting_id),
    ).toEqual(["b", "c", "a"]);
    expect(output.results[0].passages[0].start_ms).toBe(120_000);
    expect(output.indexed_meetings).toBe(3);
  });
});
