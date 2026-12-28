import type { ToolSet } from "ai";
import { describe, expect, it, vi } from "vitest";

vi.mock("~/db", () => ({ liveQueryClient: { execute: vi.fn() } }));

import { followFolderInScope, restrictToolsToScope } from "./scope";

const run = (tools: ToolSet, name: string, input: unknown) =>
  (
    tools[name] as unknown as {
      execute: (input: unknown, options: unknown) => Promise<unknown>;
    }
  ).execute(input, {});

it("stays closed when its only folder is deleted", () => {
  const range = { from: "2026-12-01", to: "2026-12-08" };
  const scope = { meetings: [], folders: ["Work/Plans"], range };
  expect(followFolderInScope(scope, "Work", null).folders).toEqual([
    "Work/Plans",
  ]);
  expect(followFolderInScope(scope, "Work", "Job").folders).toEqual([
    "Job/Plans",
  ]);
  expect(
    followFolderInScope({ ...scope, folders: ["Work", "Home"] }, "Work", null)
      .folders,
  ).toEqual(["Home"]);
});

describe("restrictToolsToScope", () => {
  const allowed = new Set(["in-1", "in-2"]);
  const tools = {
    list_meetings: {
      execute: async () => ({
        meetings: [{ id: "in-1" }, { id: "out" }],
        pagination: {},
      }),
    },
    get_meeting: {
      execute: async ({ meeting_id }: { meeting_id: string }) => ({
        id: meeting_id,
      }),
    },
    search_meeting_content: {
      execute: async (input: { meeting_ids: string[] }) => ({
        results: input.meeting_ids.map((id) => ({ meeting_id: id })),
      }),
    },
    semantic_search: {
      execute: async (input: { limit: number }) => ({
        results: [
          { meeting_id: "out" },
          { meeting_id: "in-2" },
          { meeting_id: "in-1" },
        ].slice(0, input.limit),
      }),
    },
    review_meetings: {
      execute: async (input: { meeting_ids: string[] }) => ({
        meetings: input.meeting_ids.map((id) => ({ meeting_id: id })),
      }),
    },
    move_meetings_to_folder: { execute: async () => ({ moved: 1 }) },
  } as unknown as ToolSet;
  const scoped = restrictToolsToScope(tools, allowed);

  it("keeps only meetings inside the scope and leaves out tools that change data", async () => {
    expect(Object.keys(scoped)).not.toContain("move_meetings_to_folder");
    expect(await run(scoped, "list_meetings", {})).toMatchObject({
      meetings: [{ id: "in-1" }],
    });
    await expect(
      run(scoped, "get_meeting", { meeting_id: "out" }),
    ).rejects.toThrow(/outside/);
    expect(
      await run(scoped, "search_meeting_content", {
        query: "x",
        meeting_ids: ["out", "in-2"],
      }),
    ).toEqual({ results: [{ meeting_id: "in-2" }] });
    expect(
      await run(scoped, "semantic_search", { query: "x", limit: 1 }),
    ).toEqual({ results: [{ meeting_id: "in-2" }] });
    expect(await run(scoped, "review_meetings", {})).toEqual({
      meetings: [...allowed].map((id) => ({ meeting_id: id })),
    });
  });
});
