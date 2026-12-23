import { t } from "@lingui/core/macro";
import { queryOptions, useQuery } from "@tanstack/react-query";

import { commands, type Connection, type Model } from "@anlg/plugin-server";

import {
  loadNoteSpace,
  type NoteSpace,
  type Team,
  useNoteSpace,
} from "./queries";

import { serverRequest, unwrap, useConnections } from "~/settings/servers/api";

export type ModelUse = "transcription" | "llm";

export type TeamEndpoint = { baseUrl: string; apiKey: string; model: string };

/** Which models a note is handled by. */
export type NoteModels =
  | { status: "loading" }
  // The models chosen in Settings.
  | { status: "own"; team: Team | null }
  | { status: "team"; team: Team; endpoint: TeamEndpoint };

function trimmed(url: string): string {
  try {
    return new URL(url).href.replace(/\/+$/, "");
  } catch {
    return url.trim().replace(/\/+$/, "");
  }
}

/** The company server behind `url`, when it is one this app is connected to. */
export function companyServerAt(
  url: string | null | undefined,
  connections: readonly Connection[],
): Connection | null {
  if (!url) return null;
  const target = trimmed(url);
  return (
    connections.find((connection) => {
      if (connection.personal !== false) return false;
      const base = trimmed(connection.url);
      return target === base || target.startsWith(`${base}/`);
    }) ?? null
  );
}

/**
 * The company server that must not see this note, when the chosen models run
 * on one: personal notes never go to a company's server, and one company's
 * notes never go to another's.
 */
export function blockedServer(
  url: string | null | undefined,
  team: Team | null,
  connections: readonly Connection[],
): Connection | null {
  const server = companyServerAt(url, connections);
  return server && server.id !== team?.connectionId ? server : null;
}

/** The team server's model in use; null when the team set none up. */
async function loadTeamEndpoint(
  connectionId: string,
  use: ModelUse,
): Promise<TeamEndpoint | null> {
  const [endpoint, model] = await Promise.all([
    unwrap(commands.aiEndpoint(connectionId)),
    serverRequest<Model[]>(connectionId, "GET", "/v1/models").then(
      (models) =>
        models.find((model) => model.kind === use && model.inUse)?.id ?? null,
      // Away for now: the server picks its model when the work gets there.
      () => "default",
    ),
  ]);
  return model ? { ...endpoint, model } : null;
}

const teamEndpointQuery = (connectionId: string, use: ModelUse) =>
  queryOptions({
    queryKey: ["servers", connectionId, "note-models", use],
    queryFn: () => loadTeamEndpoint(connectionId, use),
    staleTime: 60_000,
  });

export function useNoteModels(
  sessionId: string | undefined,
  use: ModelUse,
): NoteModels {
  const space = useNoteSpace(sessionId);
  const team = space?.team ?? null;
  const usesTeam = team?.models === "team";
  const endpoint = useQuery({
    ...teamEndpointQuery(team?.connectionId ?? "", use),
    enabled: usesTeam,
  });
  if (!space || (usesTeam && endpoint.isPending)) return { status: "loading" };
  return team && usesTeam && endpoint.data
    ? { status: "team", team, endpoint: endpoint.data }
    : { status: "own", team };
}

export async function loadNoteModels(
  { team }: NoteSpace,
  use: ModelUse,
): Promise<Exclude<NoteModels, { status: "loading" }>> {
  if (team?.models === "team") {
    const endpoint = await loadTeamEndpoint(team.connectionId, use);
    if (endpoint) return { status: "team", team, endpoint };
  }
  return { status: "own", team };
}

export async function loadConnections(): Promise<Connection[]> {
  return (await unwrap(commands.connections())) ?? [];
}

const NO_CONNECTIONS: Connection[] = [];

/** `blockedServer` for a hook; `checked` is false until the servers are known. */
export function useBlockedServer(
  url: string | null | undefined,
  team: Team | null,
): { checked: boolean; server: Connection | null } {
  const { data, isPending } = useConnections();
  return {
    checked: !isPending,
    server: blockedServer(url, team, data ?? NO_CONNECTIONS),
  };
}

/**
 * Stops a note's audio from reaching a company server it has no business
 * with, whatever chose the server. Checked again as the work starts, because
 * the note may have moved since a screen read its models.
 */
export async function assertNoteMayUse(
  sessionId: string,
  url: string,
): Promise<void> {
  if (!/^https?:/i.test(url)) return;
  const connections = await loadConnections();
  if (!companyServerAt(url, connections)) return;
  const { team } = await loadNoteSpace(sessionId);
  const server = blockedServer(url, team, connections);
  if (server) throw new Error(companyServerMessage(server.name));
}

export function companyServerMessage(name: string): string {
  return t`The model chosen in Settings runs on ${name}, a company's server. What is personal is not sent there: choose another model for it.`;
}
