import { useQueries } from "@tanstack/react-query";
import type { ToolSet } from "ai";
import { useMemo } from "react";
import { create } from "zustand";

import {
  commands as agentCommands,
  type JsonValue,
  type McpServerConfig,
} from "@anlg/plugin-agent";

import {
  buildMcpTools,
  type McpApprovalRequest,
  type McpServer,
  parseMcpServers,
  toServerConfig,
} from "./servers";

import { hidePrivateDataIn } from "~/ai/private-data";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";
import { isLoopbackUrl } from "~/shared/network-proxy";

type PendingApproval = McpApprovalRequest & {
  resolve: (approved: boolean) => void;
};

/** Calls waiting for the person to allow or decline them, by tool call id. */
export const useMcpApprovalStore = create<{
  pending: Record<string, PendingApproval>;
  request: (request: McpApprovalRequest) => Promise<boolean>;
  resolve: (toolCallId: string, approved: boolean) => void;
}>((set, get) => ({
  pending: {},
  request: (request) =>
    new Promise<boolean>((resolve) => {
      set((state) => ({
        pending: {
          ...state.pending,
          [request.toolCallId]: { ...request, resolve },
        },
      }));
    }),
  resolve: (toolCallId, approved) => {
    const entry = get().pending[toolCallId];
    if (!entry) return;
    const { [toolCallId]: _, ...rest } = get().pending;
    set({ pending: rest });
    entry.resolve(approved);
  },
}));

export function useMcpServers(): McpServer[] {
  const raw = useConfigValue("chat_mcp_servers");
  return useMemo(() => parseMcpServers(raw), [raw]);
}

export function mcpToolsQueryKey(server: McpServer) {
  return ["chat-mcp-tools", server.id, server.transport] as const;
}

export async function listMcpTools(server: McpServer) {
  const result = await agentCommands.mcpListTools(toServerConfig(server));
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

async function callMcpTool(
  server: McpServerConfig,
  tool: string,
  args: JsonValue,
) {
  const result = await agentCommands.mcpCallTool(server, tool, args);
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * Whether nothing a server is sent leaves this computer. One started as a
 * command usually talks to an online service, so only a loopback address
 * counts.
 */
function runsOnThisComputer(transport: McpServerConfig["transport"]) {
  try {
    return transport.kind === "http" && isLoopbackUrl(new URL(transport.url));
  } catch {
    return false;
  }
}

/** The chat tools of every enabled server that answered. */
export function useMcpTools(): ToolSet {
  const servers = useMcpServers().filter(
    (server) => server.enabled && !isAppStoreBuild(),
  );
  const results = useQueries({
    queries: servers.map((server) => ({
      queryKey: mcpToolsQueryKey(server),
      queryFn: () => listMcpTools(server),
      staleTime: 5 * 60_000,
      retry: false,
    })),
  });
  const entries = servers.flatMap((server, index) => {
    const tools = results[index]?.data;
    return tools ? [{ server, tools }] : [];
  });
  const signature = JSON.stringify(entries);

  // Keyed by content: the queries hand back new arrays on every render.
  return useMemo(
    () =>
      buildMcpTools(entries, {
        call: async (server, tool, args) => {
          if (runsOnThisComputer(server.transport)) {
            return callMcpTool(server, tool, args);
          }
          // The chat's model wrote these with the real values back in place.
          const hidden = await hidePrivateDataIn(args);
          return hidden.restore(await callMcpTool(server, tool, hidden.value));
        },
        approve: (request) => useMcpApprovalStore.getState().request(request),
      }),
    [signature],
  );
}
