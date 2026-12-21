import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  listAgentActivity: vi.fn(),
  connections: vi.fn(),
  request: vi.fn(),
}));

vi.mock("@anlg/plugin-db", async (original) => ({
  ...(await original<object>()),
  agentCommands: { listAgentActivity: mocks.listAgentActivity },
}));
vi.mock("@anlg/plugin-server", () => ({
  commands: { connections: mocks.connections },
  events: {},
}));
vi.mock("./api", async (original) => ({
  ...(await original<object>()),
  serverRequest: mocks.request,
}));

import { describeActivity } from "./agent-activity";
import { agentChangesSince } from "./agent-notices";
import { accessIsComplete, NO_ACCESS } from "./agent-scope";
import { isTaxId } from "./cloud";
import { placeOf } from "./processing";
import { publicationKind } from "./publish";
import { mimeOf } from "./upload";

describe("an agent's access", () => {
  it("must name at least one thing to read", () => {
    expect(accessIsComplete(NO_ACCESS)).toBe(false);
    expect(accessIsComplete({ ...NO_ACCESS, writeNotes: true })).toBe(false);
    expect(accessIsComplete({ ...NO_ACCESS, tags: ["client"] })).toBe(true);
    expect(accessIsComplete({ ...NO_ACCESS, annotations: true })).toBe(true);
  });
});

describe("agentChangesSince", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.listAgentActivity.mockResolvedValue({
      status: "ok",
      data: [
        {
          id: "local",
          connection_name: "Claude Code",
          summary: "Replied",
          created_at: new Date(3_000).toISOString(),
        },
      ],
    });
    mocks.connections.mockResolvedValue({
      status: "ok",
      data: [{ id: "up" }, { id: "down" }],
    });
    mocks.request.mockImplementation(async (id: string) => {
      if (id === "down") throw new Error("offline");
      return [
        { id: "old", clientName: "Claude", summary: "Old", createdAt: 500 },
        { id: "new", clientName: "Claude", summary: "New", createdAt: 2_000 },
      ];
    });
  });

  it("joins this computer and the servers that answer, oldest first", async () => {
    const changes = await agentChangesSince(1_000);
    expect(changes.map((change) => [change.id, change.tab])).toEqual([
      ["new", "agents"],
      ["local", "developers"],
    ]);
  });
});

describe("describeActivity", () => {
  it("knows the lines the MCP servers write and keeps the others", () => {
    expect(describeActivity("Listed 3 next steps")).toBe(
      "Listed next steps: 3",
    );
    expect(describeActivity("Searched by meaning, 2 found")).toBe(
      "Searched meetings: 2 found",
    );
    expect(describeActivity("Created the note Read me")).toBe(
      "Created the note Read me",
    );
    expect(describeActivity("Did something new")).toBe("Did something new");
  });
});

describe("server helpers", () => {
  it("accepts a CPF or a CNPJ, with or without punctuation", () => {
    expect(isTaxId("123.456.789-09")).toBe(true);
    expect(isTaxId("12345678000195")).toBe(true);
    expect(isTaxId("1234")).toBe(false);
  });

  it("tells where a server processes", () => {
    const settings = { executor: "server", gpuSttUrl: null, gpuLlmUrl: null };
    const place = (change: object) =>
      placeOf({ ...settings, ...change } as Parameters<typeof placeOf>[0]);
    expect(place({})).toBe("server");
    expect(place({ gpuSttUrl: "http://gpu:8000" })).toBe("gpu");
    expect(place({ executor: "run_pod" })).toBe("runpod");
  });

  it("knows what a file is", () => {
    expect(mimeOf("/a/Clip.MP4")).toBe("video/mp4");
    expect(mimeOf("/a/file.xyz")).toBe("application/octet-stream");
    expect(publicationKind("image/gif")).toBe("gif");
    expect(publicationKind("application/pdf")).toBeNull();
  });
});
