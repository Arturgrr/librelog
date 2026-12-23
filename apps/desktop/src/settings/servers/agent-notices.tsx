import { t } from "@lingui/core/macro";
import { useQueryClient } from "@tanstack/react-query";

import { agentCommands } from "@anlg/plugin-db";
import { commands, type McpActivity } from "@anlg/plugin-server";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { describeActivity } from "./agent-activity";
import { serverRequest, unwrap } from "./api";

import { useTabs } from "~/store/zustand/tabs";

const EVERY_MS = 30_000;
const SEEN_KEY = "librelog:agent-notices-seen";

export type AgentChange = {
  id: string;
  agent: string;
  summary: string;
  at: number;
  /** Where its history is. */
  tab: "developers" | "agents";
};

/** What agents changed since `since`, here and on every server, oldest first. */
export async function agentChangesSince(since: number): Promise<AgentChange[]> {
  const changes: AgentChange[] = [];
  const local = await agentCommands.listAgentActivity({
    connection_id: null,
    writes: true,
    before: null,
    limit: 20,
  });
  if (local.status === "ok") {
    for (const entry of local.data) {
      // The app shows a recording and a proposal as they happen.
      if (
        entry.tool === "control_recording" ||
        entry.tool === "propose_live_item"
      )
        continue;
      changes.push({
        id: entry.id,
        agent: entry.connection_name,
        summary: entry.summary,
        at: Date.parse(entry.created_at),
        tab: "developers",
      });
    }
  }
  const connections = (await unwrap(commands.connections())) ?? [];
  await Promise.all(
    connections.map(async (connection) => {
      try {
        const activity = await serverRequest<McpActivity[]>(
          connection.id,
          "GET",
          "/v1/mcp/activity?writes=true&limit=20",
        );
        for (const entry of activity)
          changes.push({
            id: entry.id,
            agent: entry.clientName,
            summary: entry.summary,
            at: entry.createdAt,
            tab: "agents",
          });
      } catch {
        // A server away has nothing to tell now; the next check asks again.
      }
    }),
  );
  return changes
    .filter((change) => change.at > since)
    .sort((a, b) => a.at - b.at);
}

function tell(changes: AgentChange[]) {
  const last = changes[changes.length - 1]!;
  toast.info(
    changes.length === 1
      ? describeActivity(last.summary)
      : t`Agents made ${changes.length} changes`,
    {
      description:
        changes.length === 1 ? last.agent : describeActivity(last.summary),
      duration: 8_000,
      action: {
        label: t`See`,
        onClick: () =>
          useTabs
            .getState()
            .openNew({ type: "settings", state: { tab: last.tab } }),
      },
    },
  );
}

/** Says when an agent replies to an annotation, resolves it or edits a note. */
export function AgentNotices() {
  const queryClient = useQueryClient();
  useMountEffect(() => {
    let seen = Number(localStorage.getItem(SEEN_KEY)) || Date.now();
    let checking = false;
    const check = async () => {
      if (checking) return;
      checking = true;
      try {
        const changes = await agentChangesSince(seen);
        if (changes.length === 0) return;
        seen = changes[changes.length - 1]!.at;
        localStorage.setItem(SEEN_KEY, String(seen));
        void queryClient.invalidateQueries({ queryKey: ["annotate"] });
        void queryClient.invalidateQueries({ queryKey: ["servers"] });
        tell(changes);
      } catch (error) {
        console.error("[agents] notices", error);
      } finally {
        checking = false;
      }
    };
    void check();
    const timer = setInterval(() => void check(), EVERY_MS);
    return () => clearInterval(timer);
  });
  return null;
}
