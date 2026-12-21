import { describe, expect, it, vi } from "vitest";

import type { McpTool } from "@anlg/plugin-agent";

import {
  buildMcpTools,
  type McpServer,
  mcpToolKey,
  parseKeyValueLines,
  parseMcpServers,
  splitCommandLine,
} from "./servers";

const server: McpServer = {
  id: "s1",
  name: "Linear Tools",
  enabled: true,
  transport: { kind: "stdio", command: "npx", args: ["-y", "linear"] },
  ask: "writes",
  disabledTools: ["hidden"],
};

const tool = (name: string, readOnly: boolean): McpTool => ({
  name,
  title: null,
  description: `Does ${name}`,
  input_schema: { type: "object", properties: {} },
  read_only: readOnly,
});

const run = (set: Record<string, unknown>, key: string) =>
  (
    set[key] as { execute: (input: unknown, options: unknown) => unknown }
  ).execute({ q: 1 }, { toolCallId: "call-1", messages: [] });

describe("MCP servers", () => {
  it("keeps only well-formed servers and defaults them to off and asking before writes", () => {
    const parsed = parseMcpServers(
      JSON.stringify([
        { id: "a", name: "A", transport: { kind: "http", url: "https://x" } },
        { id: "b", name: "B", transport: { kind: "stdio" } },
        "junk",
      ]),
    );
    expect(parsed).toEqual([
      {
        id: "a",
        name: "A",
        enabled: false,
        transport: { kind: "http", url: "https://x" },
        ask: "writes",
        disabledTools: [],
      },
    ]);
    expect(parseMcpServers("{")).toEqual([]);
  });

  it("splits a command line with quotes", () => {
    expect(splitCommandLine(`npx -y "@scope/server" --dir 'My Files'`)).toEqual(
      ["npx", "-y", "@scope/server", "--dir", "My Files"],
    );
  });

  it("reads env lines and header lines", () => {
    expect(
      parseKeyValueLines("API_KEY=a:b\nAuthorization: Bearer t=1\n\nbad"),
    ).toEqual({ API_KEY: "a:b", Authorization: "Bearer t=1" });
  });

  it("names tools within provider limits and without clashes", () => {
    const taken = new Set<string>();
    const first = mcpToolKey("Linear Tools", "list.issues", taken);
    expect(first).toBe("mcp__Linear_Tools__list_issues");
    taken.add(first);
    expect(mcpToolKey("Linear Tools", "list issues", taken)).toBe(
      "mcp__Linear_Tools__list_issues_2",
    );
    expect(mcpToolKey("s".repeat(80), "t", new Set())).toHaveLength(64);
  });

  it("asks before a tool that may write and calls it only when allowed", async () => {
    const call = vi.fn(async () => ({
      content: [{ type: "text", text: "ok" }],
      structured_content: null,
      is_error: false,
    }));
    const approve = vi.fn(async () => false);
    const tools = buildMcpTools(
      [
        {
          server,
          tools: [
            tool("read", true),
            tool("write", false),
            tool("hidden", true),
          ],
        },
      ],
      { call, approve },
    );
    expect(Object.keys(tools)).toEqual([
      "mcp__Linear_Tools__read",
      "mcp__Linear_Tools__write",
    ]);

    await run(tools, "mcp__Linear_Tools__read");
    expect(approve).not.toHaveBeenCalled();
    expect(call).toHaveBeenCalledWith(
      { id: "s1", name: "Linear Tools", transport: server.transport },
      "read",
      { q: 1 },
    );

    const declined = await run(tools, "mcp__Linear_Tools__write");
    expect(approve).toHaveBeenCalledWith({
      toolCallId: "call-1",
      serverName: "Linear Tools",
      toolName: "write",
    });
    expect(declined).toMatchObject({ status: "declined" });
    expect(call).toHaveBeenCalledTimes(1);
  });

  it("asks before every call when the server is set to, and skips servers that are off", async () => {
    const approve = vi.fn(async () => true);
    const call = vi.fn(async () => ({
      content: [],
      structured_content: null,
      is_error: false,
    }));
    const tools = buildMcpTools(
      [
        { server: { ...server, ask: "always" }, tools: [tool("read", true)] },
        {
          server: { ...server, id: "off", name: "Off", enabled: false },
          tools: [tool("x", true)],
        },
      ],
      { call, approve },
    );
    expect(Object.keys(tools)).toEqual(["mcp__Linear_Tools__read"]);
    await run(tools, "mcp__Linear_Tools__read");
    expect(approve).toHaveBeenCalledOnce();
    expect(call).toHaveBeenCalledOnce();
  });
});
