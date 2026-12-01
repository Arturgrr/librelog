import { beforeEach, describe, expect, it, vi } from "vitest";

import { searchMeetingContent } from "./note-files";
import { buildSearchMeetingsTool } from "./search-meetings";

import { loadSessionSummariesByFolder } from "~/session/queries";

vi.mock("./note-files", () => ({
  searchMeetingContent: vi.fn(),
}));

vi.mock("~/session/queries", () => ({
  loadSessionSummariesByFolder: vi.fn(),
}));

vi.mock("~/session/sensitive", () => ({
  loadSensitiveSessionIds: async () => new Set(["meeting-sensitive"]),
}));

describe("search meetings chat tool", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("keeps full-content search results behind meeting vocabulary, without sensitive meetings", async () => {
    const search = vi.fn().mockResolvedValue([
      {
        score: 0.95,
        document: {
          id: "meeting-sensitive",
          type: "session",
          title: "Contract dispute",
          content: "contract renewal",
          created_at: 150,
        },
      },
      {
        score: 0.9,
        document: {
          id: "human-1",
          type: "human",
          title: "Ada",
          content: "contract renewal",
          created_at: 100,
        },
      },
      {
        score: 0.8,
        document: {
          id: "meeting-1",
          type: "session",
          title: "Customer call",
          content: "Discussed contract renewal timing and next steps.",
          created_at: 200,
        },
      },
    ]);
    const meetingSearchTool = buildSearchMeetingsTool({ search } as any);

    const result = await (meetingSearchTool as any).execute({
      query: "contract renewal",
      filters: {
        created_at: { kind: "absolute", gte: 100, lte: 300 },
      },
      limit: 1,
    });

    expect(search).toHaveBeenCalledWith("contract renewal", {
      created_at: {
        gte: 100,
        lte: 300,
        gt: undefined,
        lt: undefined,
        eq: undefined,
      },
    });
    expect(result).toEqual({
      results: [
        {
          id: "meeting-1",
          title: "Customer call",
          excerpt: "Discussed contract renewal timing and next steps.",
          score: 0.8,
          created_at: 200,
        },
      ],
    });
  });

  it("searches only the active folder instead of post-filtering global hits", async () => {
    const search = vi.fn();
    const meetingSearchTool = buildSearchMeetingsTool({
      search,
      getFolderFilter: () => "CS 101",
    } as any);

    vi.mocked(loadSessionSummariesByFolder).mockResolvedValue([
      {
        id: "cs-101",
        title: "CS 101 lecture",
        created_at: "2026-08-01T00:00:00.000Z",
      },
    ]);
    vi.mocked(searchMeetingContent).mockResolvedValue({
      query: "midterm",
      scanned: 1,
      results: [
        {
          sessionId: "cs-101",
          title: "CS 101 lecture",
          date: "2026-08-01T00:00:00.000Z",
          score: 0.8,
          snippets: [{ section: "Raw note", text: "midterm review" }],
        },
      ],
    });

    const result = await (meetingSearchTool as any).execute({
      query: "midterm",
    });

    expect(search).not.toHaveBeenCalled();
    expect(searchMeetingContent).toHaveBeenCalledWith({
      query: "midterm",
      sessionIds: ["cs-101"],
      limit: 5,
    });
    expect(result.results).toEqual([
      {
        id: "cs-101",
        title: "CS 101 lecture",
        excerpt: "midterm review",
        score: 0.8,
        created_at: Date.parse("2026-08-01T00:00:00.000Z"),
      },
    ]);
  });

  it("filters folder meetings by session created_at", async () => {
    const search = vi.fn();
    const meetingSearchTool = buildSearchMeetingsTool({
      search,
      getFolderFilter: () => "CS 101",
    } as any);
    const createdAt = "2026-08-15T10:00:00.000Z";

    vi.mocked(loadSessionSummariesByFolder).mockResolvedValue([
      {
        id: "cs-101",
        title: "CS 101 lecture",
        created_at: createdAt,
      },
      {
        id: "old",
        title: "Old lecture",
        created_at: "2025-01-01T00:00:00.000Z",
      },
    ]);

    const result = await (meetingSearchTool as any).execute({
      query: "",
      filters: {
        created_at: {
          kind: "absolute",
          gte: Date.parse("2026-08-14T00:00:00.000Z"),
          lte: Date.parse("2026-08-16T00:00:00.000Z"),
        },
      },
    });

    expect(search).not.toHaveBeenCalled();
    expect(result.results).toEqual([
      {
        id: "cs-101",
        title: "CS 101 lecture",
        excerpt: "",
        score: 0,
        created_at: Date.parse(createdAt),
      },
    ]);
  });

  it("searches mentioned folders instead of the sidebar folder", async () => {
    const search = vi.fn();
    const meetingSearchTool = buildSearchMeetingsTool({
      search,
      getFolderFilter: () => "Sidebar",
    } as any);

    vi.mocked(loadSessionSummariesByFolder).mockImplementation(
      async (folder: string) =>
        (folder === "Mentioned"
          ? [
              {
                id: "m1",
                title: "Mentioned note",
                created_at: "2026-08-01T09:00:00.000Z",
              },
            ]
          : []) as any,
    );
    vi.mocked(searchMeetingContent).mockResolvedValue({
      results: [
        {
          sessionId: "m1",
          title: "Mentioned note",
          snippets: [{ text: "needle" }],
          score: 2,
        },
      ],
    } as any);

    const result = await (meetingSearchTool as any).execute(
      { query: "needle" },
      {
        experimental_context: {
          currentSessionId: undefined,
          mentionedFolderPaths: ["Mentioned"],
        },
      },
    );

    expect(result.results).toEqual([
      expect.objectContaining({ id: "m1", title: "Mentioned note" }),
    ]);
    expect(loadSessionSummariesByFolder).toHaveBeenCalledWith("Mentioned");
    expect(loadSessionSummariesByFolder).not.toHaveBeenCalledWith("Sidebar");
  });

  it("deduplicates meetings from overlapping mentioned folders", async () => {
    const meetingSearchTool = buildSearchMeetingsTool({
      search: vi.fn(),
      getFolderFilter: () => null,
    } as any);

    const alpha = {
      id: "alpha",
      title: "Alpha note",
      created_at: "2026-08-03T09:00:00.000Z",
    };
    const beta = {
      id: "beta",
      title: "Beta note",
      created_at: "2026-08-02T09:00:00.000Z",
    };
    vi.mocked(loadSessionSummariesByFolder).mockImplementation(
      async (folder: string) =>
        (folder === "Projects"
          ? [alpha, beta]
          : folder === "Projects/Alpha"
            ? [alpha]
            : []) as any,
    );
    vi.mocked(searchMeetingContent).mockImplementation(
      async ({ sessionIds }: { sessionIds?: string[] }) =>
        ({
          results: (sessionIds ?? []).map((sessionId) => ({
            sessionId,
            title: sessionId === "alpha" ? "Alpha note" : "Beta note",
            snippets: [{ text: "needle" }],
            score: sessionId === "alpha" ? 3 : 2,
          })),
        }) as any,
    );

    const result = await (meetingSearchTool as any).execute(
      { query: "needle", limit: 2 },
      {
        experimental_context: {
          currentSessionId: undefined,
          mentionedFolderPaths: ["Projects", "Projects/Alpha"],
        },
      },
    );

    expect(result.results.map((meeting: { id: string }) => meeting.id)).toEqual(
      ["alpha", "beta"],
    );
  });

  it("returns no meetings when the active folder is empty", async () => {
    const search = vi.fn();
    const meetingSearchTool = buildSearchMeetingsTool({
      search,
      getFolderFilter: () => "CS 101",
    } as any);

    vi.mocked(loadSessionSummariesByFolder).mockResolvedValue([]);

    const result = await (meetingSearchTool as any).execute({
      query: "midterm",
    });

    expect(result).toEqual({ results: [] });
    expect(search).not.toHaveBeenCalled();
    expect(searchMeetingContent).not.toHaveBeenCalled();
  });
});
