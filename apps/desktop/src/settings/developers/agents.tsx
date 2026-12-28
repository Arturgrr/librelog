import { Trans, useLingui } from "@lingui/react/macro";
import {
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query";
import { useState } from "react";

import { commands as annotate } from "@anlg/plugin-annotate";
import {
  type AgentConnection,
  type AgentScope,
  agentCommands,
  type UpdateAgentConnection,
} from "@anlg/plugin-db";
import { Cpu } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Switch } from "@anlg/ui/components/ui/switch";
import { toast } from "@anlg/ui/components/ui/toast";

import { useLiveQuery } from "~/db";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { AgentHistory } from "~/settings/servers/agent-history";
import {
  type AgentAccess,
  AgentAccessDialog,
  NO_ACCESS,
  useAccessSummary,
} from "~/settings/servers/agent-scope";
import { timeAgo, unwrap } from "~/settings/servers/api";
import { DataTable, ServerSection } from "~/settings/servers/ui";

function accessOf(scope: AgentScope | null): AgentAccess | null {
  if (!scope) return null;
  return {
    allMeetings: scope.all_meetings ?? false,
    folders: scope.folders ?? [],
    wholeFolders: scope.whole_folders ?? [],
    tags: scope.tags ?? [],
    annotations: scope.annotations ?? false,
    writeNotes: scope.write_notes ?? false,
    controlRecording: scope.control_recording ?? false,
    onlyMeeting: scope.only_meeting ?? undefined,
  };
}

function scopeOf(access: AgentAccess): AgentScope {
  return {
    all_meetings: access.allMeetings,
    folders: access.folders,
    whole_folders: access.wholeFolders,
    tags: access.tags,
    annotations: access.annotations,
    write_notes: access.writeNotes,
    control_recording: access.controlRecording ?? false,
  };
}

const time = (iso: string | null) => (iso ? Date.parse(iso) : null);

/** Changes when an agent, in its own process, connects or does something. */
function useAgentDataVersion() {
  const { data = "" } = useLiveQuery<
    { agents: string | null; activity: string | null },
    string
  >({
    sql: `
      SELECT
        (SELECT COALESCE(MAX(updated_at), '') || COUNT(*) || COALESCE(MAX(last_used_at), '') FROM agent_connections) AS agents,
        (SELECT COALESCE(MAX(created_at), '') || COUNT(undone_at) FROM agent_activity) AS activity
    `,
    params: [],
    mapRows: (rows) => `${rows[0]?.agents}:${rows[0]?.activity}`,
  });
  return data;
}

export const refreshAgents = (queryClient: QueryClient) =>
  queryClient.invalidateQueries({ queryKey: ["local-agents"] });

const showError = (error: Error) => {
  toast.error(error.message);
};

/** The agents that use Librelog's MCP on this computer. */
export function LocalAgentsSection() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const summary = useAccessSummary();
  const [editing, setEditing] = useState<AgentConnection | null>(null);
  const version = useAgentDataVersion();
  const agents = useQuery({
    queryKey: ["local-agents", "connections", version],
    queryFn: async () => unwrap(await agentCommands.listAgentConnections()),
    placeholderData: (previous) => previous,
  });
  const refresh = () => refreshAgents(queryClient);
  const onError = showError;
  const update = useMutation({
    mutationFn: async ({
      id,
      ...change
    }: { id: string } & Partial<UpdateAgentConnection>) =>
      unwrap(
        await agentCommands.updateAgentConnection(id, {
          name: null,
          enabled: null,
          scope: null,
          ...change,
        }),
      ),
    onSuccess: refresh,
    onError,
  });
  const remove = useMutation({
    mutationFn: async (id: string) =>
      unwrap(await agentCommands.deleteAgentConnection(id)),
    onSuccess: refresh,
    onError,
  });
  return (
    <>
      <ServerSection
        title={<Trans>Agents</Trans>}
        description={
          <Trans>
            Agents on this computer that use the MCP server. Each one reads
            nothing until you choose what it can access. Those set up before
            this version keep reading, but not writing.
          </Trans>
        }
      >
        {agents.isError && (
          <p role="alert" className="text-destructive text-sm">
            {localizeExternalMessage(agents.error.message)}
          </p>
        )}
        <DataTable
          head={[t`Agent`, t`Last used`, t`On`, ""]}
          empty={
            agents.isSuccess ? (
              <Trans>
                No agent yet. Copy the MCP config above into one, and it appears
                here the first time it connects.
              </Trans>
            ) : (
              <></>
            )
          }
          rows={(agents.data ?? []).map((agent) => ({
            key: agent.id,
            cells: [
              <div className="flex items-start gap-2">
                <Cpu className="mt-0.5 size-4 shrink-0" />
                <div className="flex flex-col">
                  <span className="font-medium">
                    {agent.id === "earlier-agents"
                      ? t`Agents set up before 0.22`
                      : agent.name}
                  </span>
                  <span className="text-muted-foreground text-xs">
                    {summary(accessOf(agent.scope))}
                  </span>
                </div>
              </div>,
              <span className="text-xs whitespace-nowrap">
                {timeAgo(time(agent.last_used_at))}
              </span>,
              <Switch
                aria-label={t`Allow ${agent.name}`}
                checked={agent.enabled}
                onCheckedChange={(enabled) =>
                  update.mutate({ id: agent.id, enabled })
                }
              />,
              <div className="flex justify-end gap-1">
                {!agent.scope?.only_meeting && (
                  <Button
                    variant={agent.scope ? "outline" : "default"}
                    size="sm"
                    onClick={() => setEditing(agent)}
                  >
                    {agent.scope ? (
                      <Trans>Access</Trans>
                    ) : (
                      <Trans>Choose access</Trans>
                    )}
                  </Button>
                )}
                <Button
                  variant="ghost"
                  size="sm"
                  className="text-danger"
                  onClick={() => remove.mutate(agent.id)}
                >
                  <Trans>Remove</Trans>
                </Button>
              </div>,
            ],
          }))}
        />
      </ServerSection>
      {editing && (
        <AgentAccessDialog
          key={editing.id}
          name={editing.name}
          access={
            accessOf(editing.scope) ?? { ...NO_ACCESS, controlRecording: false }
          }
          saving={update.isPending}
          onClose={() => setEditing(null)}
          onSave={(access) =>
            update.mutate(
              { id: editing.id, scope: scopeOf(access) },
              { onSuccess: () => setEditing(null) },
            )
          }
        />
      )}
    </>
  );
}

/** What the agents read and changed, each change with its undo. */
export function LocalAgentHistory() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const version = useAgentDataVersion();
  const activity = useQuery({
    queryKey: ["local-agents", "activity", version],
    queryFn: async () =>
      unwrap(
        await agentCommands.listAgentActivity({
          connection_id: null,
          before: null,
          limit: 100,
        }),
      ),
    placeholderData: (previous) => previous,
  });
  const undo = useMutation({
    mutationFn: async (id: string) => {
      const dir = await annotate.annotationsDir();
      unwrap(
        await agentCommands.undoAgentActivity(
          id,
          dir.status === "ok" ? dir.data : "",
        ),
      );
    },
    onSuccess: () => {
      toast.success(t`Undone`);
      void queryClient.invalidateQueries({ queryKey: ["annotate"] });
      return refreshAgents(queryClient);
    },
    onError: showError,
  });

  return (
    <AgentHistory
      entries={(activity.data ?? []).map((entry) => ({
        id: entry.id,
        agent: entry.connection_name,
        summary: entry.summary,
        write: entry.kind === "write",
        canUndo: entry.can_undo,
        undone: entry.undone_at !== null,
        at: time(entry.created_at) ?? 0,
      }))}
      undoing={undo.isPending}
      onUndo={(id) => undo.mutate(id)}
    />
  );
}
