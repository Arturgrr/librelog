import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  execute: vi.fn(),
}));

vi.mock("~/db", () => ({
  liveQueryClient: { execute: mocks.execute },
  useLiveQuery: () => ({ data: [] }),
}));

import {
  FOLDER_PATHS_SQL,
  FOLDER_WORKSPACES_SQL,
  loadSessionSummariesByFolder,
} from "./folders";

describe("folder path listing", () => {
  it("keeps folders that have notes, materials, or a catalog row", () => {
    expect(FOLDER_PATHS_SQL).toContain("FROM sessions");
    expect(FOLDER_PATHS_SQL).toContain("FROM folder_attachments");
    expect(FOLDER_PATHS_SQL).toContain("FROM folders");
    expect(FOLDER_PATHS_SQL).toContain("UNION");
  });
});

describe("folder workspace listing", () => {
  it("includes only shared workspace assignments", () => {
    expect(FOLDER_WORKSPACES_SQL).toContain("JOIN workspaces AS workspace");
    expect(FOLDER_WORKSPACES_SQL).not.toContain("LEFT JOIN");
    expect(FOLDER_WORKSPACES_SQL).toContain("workspace.kind = 'shared'");
  });
});

describe("folder session queries", () => {
  beforeEach(() => {
    mocks.execute.mockReset();
  });

  it("loads unfiled sessions", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "unfiled",
        title: "Scratch",
        created_at: "2026-08-01T00:00:00.000Z",
        folder_path: "",
      },
    ]);

    await expect(loadSessionSummariesByFolder("")).resolves.toEqual([
      {
        id: "unfiled",
        title: "Scratch",
        created_at: "2026-08-01T00:00:00.000Z",
      },
    ]);
    expect(mocks.execute).toHaveBeenCalledWith(
      expect.stringContaining("folder_path = ''"),
      [],
    );
  });

  it("keeps nested paths under a parent folder filter", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "nested",
        title: "Week 3",
        created_at: "2026-08-10T00:00:00.000Z",
        folder_path: "CS 101/week-3",
      },
      {
        id: "other",
        title: "Other class",
        created_at: "2026-08-11T00:00:00.000Z",
        folder_path: "CS 101 Extra",
      },
    ]);

    await expect(loadSessionSummariesByFolder("CS 101")).resolves.toEqual([
      {
        id: "nested",
        title: "Week 3",
        created_at: "2026-08-10T00:00:00.000Z",
      },
    ]);
    expect(mocks.execute).toHaveBeenCalledWith(
      expect.stringContaining("folder_path = ?"),
      Array(8).fill("CS 101"),
    );
  });

  it("includes notes that are also filed in the folder", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "also",
        title: "Kickoff",
        created_at: "2026-08-12T00:00:00.000Z",
        folder_path: "Clients/ACME",
        extra_folders_json: '["CS 101/week-3"]',
      },
      {
        id: "elsewhere",
        title: "Other",
        created_at: "2026-08-13T00:00:00.000Z",
        folder_path: "Clients/ACME",
        extra_folders_json: '["CS 1010"]',
      },
    ]);

    await expect(loadSessionSummariesByFolder("CS 101")).resolves.toEqual([
      { id: "also", title: "Kickoff", created_at: "2026-08-12T00:00:00.000Z" },
    ]);
    expect(mocks.execute).toHaveBeenCalledWith(
      expect.stringContaining("FROM session_extra_folders"),
      expect.any(Array),
    );
  });
});
