import { jsonSchema, tool, type ToolSet } from "ai";

import type {
  JsonValue,
  McpCallResult,
  McpServerConfig,
  McpTool,
  McpTransport,
} from "@anlg/plugin-agent";

/** One of the person's MCP servers, as kept in the `chat_mcp_servers` setting. */
export type McpServer = {
  id: string;
  name: string;
  enabled: boolean;
  transport: McpTransport;
  /**
   * "writes" asks before a tool the server doesn't mark read-only, "always"
   * before every call. Read-only is the server's own hint, so a server the
   * person doesn't trust should ask always.
   */
  ask: "writes" | "always";
  /** Tools the chat must not see. */
  disabledTools: string[];
};

export const MCP_TOOL_PREFIX = "mcp__";

export function parseMcpServers(raw: string | undefined): McpServer[] {
  try {
    const parsed = JSON.parse(raw || "[]") as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.flatMap((entry) => {
      if (
        typeof entry?.id !== "string" ||
        typeof entry?.name !== "string" ||
        !isTransport(entry.transport)
      ) {
        return [];
      }
      return [
        {
          id: entry.id,
          name: entry.name,
          enabled: entry.enabled === true,
          transport: entry.transport,
          ask: entry.ask === "always" ? "always" : "writes",
          disabledTools: Array.isArray(entry.disabledTools)
            ? entry.disabledTools.filter(
                (name: unknown) => typeof name === "string",
              )
            : [],
        } satisfies McpServer,
      ];
    });
  } catch {
    return [];
  }
}

function isTransport(value: unknown): value is McpTransport {
  if (typeof value !== "object" || value === null) return false;
  const transport = value as Record<string, unknown>;
  return (
    (transport.kind === "stdio" && typeof transport.command === "string") ||
    (transport.kind === "http" && typeof transport.url === "string")
  );
}

export function toServerConfig(server: McpServer): McpServerConfig {
  return { id: server.id, name: server.name, transport: server.transport };
}

/**
 * Splits a command line the way a shell would for plain words and quotes, so
 * `npx -y "@scope/server" --dir "My Files"` becomes a command and its args.
 */
export function splitCommandLine(line: string): string[] {
  const words: string[] = [];
  const pattern = /"((?:[^"\\]|\\.)*)"|'([^']*)'|(\S+)/g;
  for (const match of line.matchAll(pattern)) {
    words.push(match[1]?.replace(/\\(.)/g, "$1") ?? match[2] ?? match[3]);
  }
  return words;
}

/**
 * Reads "KEY=value" (environment) or "Name: value" (headers) lines; the first
 * `=` or `:` on a line separates the name, so values may hold either.
 */
export function parseKeyValueLines(text: string): Record<string, string> {
  const entries: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const at = line.search(/[=:]/);
    if (at <= 0) continue;
    const key = line.slice(0, at).trim();
    if (key) entries[key] = line.slice(at + 1).trim();
  }
  return entries;
}

function slug(text: string): string {
  return (
    text
      .normalize("NFKD")
      .replace(/[^A-Za-z0-9_-]+/g, "_")
      .replace(/^_+|_+$/g, "") || "x"
  );
}

/**
 * The chat's name for a server's tool. Providers accept only letters, digits,
 * `_` and `-`, up to 64 characters, so the name is cut there and made unique
 * against the ones already taken.
 */
export function mcpToolKey(
  serverName: string,
  toolName: string,
  taken: ReadonlySet<string>,
): string {
  const base = `${MCP_TOOL_PREFIX}${slug(serverName)}__${slug(toolName)}`.slice(
    0,
    64,
  );
  let key = base;
  for (let n = 2; taken.has(key); n++) {
    const suffix = `_${n}`;
    key = `${base.slice(0, 64 - suffix.length)}${suffix}`;
  }
  return key;
}

export type McpApprovalRequest = {
  toolCallId: string;
  serverName: string;
  toolName: string;
};

export type McpToolDependencies = {
  call: (
    server: McpServerConfig,
    tool: string,
    args: JsonValue,
  ) => Promise<McpCallResult>;
  /** Resolves true when the person allows the call. */
  approve: (request: McpApprovalRequest) => Promise<boolean>;
};

export function buildMcpTools(
  entries: ReadonlyArray<{ server: McpServer; tools: readonly McpTool[] }>,
  deps: McpToolDependencies,
): ToolSet {
  const tools: ToolSet = {};
  const taken = new Set<string>();
  for (const { server, tools: serverTools } of entries) {
    if (!server.enabled) continue;
    const disabled = new Set(server.disabledTools);
    for (const mcpTool of serverTools) {
      if (disabled.has(mcpTool.name)) continue;
      const key = mcpToolKey(server.name, mcpTool.name, taken);
      taken.add(key);
      const mustAsk = server.ask === "always" || !mcpTool.read_only;
      tools[key] = tool({
        description: [
          `Tool "${mcpTool.title ?? mcpTool.name}" of the user's MCP server "${server.name}".`,
          mcpTool.description,
        ]
          .filter(Boolean)
          .join(" "),
        inputSchema: jsonSchema(
          mcpTool.input_schema as Parameters<typeof jsonSchema>[0],
        ),
        execute: async (input, { toolCallId }) => {
          if (
            mustAsk &&
            !(await deps.approve({
              toolCallId,
              serverName: server.name,
              toolName: mcpTool.title ?? mcpTool.name,
            }))
          ) {
            return {
              status: "declined",
              message:
                "The user declined this call. Don't retry it unless they ask.",
            };
          }
          return deps.call(
            toServerConfig(server),
            mcpTool.name,
            (input ?? {}) as JsonValue,
          );
        },
      });
    }
  }
  return tools;
}
