import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { agentCommands } from "@anlg/plugin-db";
import { CircleNotch, Copy } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { toast } from "@anlg/ui/components/ui/toast";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { refreshAgents } from "~/settings/developers/agents";
import {
  buildConnectionMcpSetup,
  useEmbeddedCli,
} from "~/settings/developers/cli";
import { copyText } from "~/settings/developers/clipboard";
import { unwrap } from "~/settings/servers/api";
import { CopyField, Ticks } from "~/settings/servers/ui";

/** Hands one meeting, and nothing else, to an agent on this computer. */
export function AgentAccessDialog({
  sessionId,
  open,
  onOpenChange,
}: {
  sessionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { statusQuery, installMutation } = useEmbeddedCli();
  const connection = useQuery({
    queryKey: ["local-agents", "meeting", sessionId],
    queryFn: async () =>
      (await unwrap(agentCommands.listAgentConnections())).find(
        (agent) => agent.enabled && agent.scope?.only_meeting === sessionId,
      ) ?? null,
    enabled: open,
  });
  const options = {
    onSuccess: () => refreshAgents(queryClient),
    onError: (error: Error) =>
      void toast.error(localizeExternalMessage(error.message)),
  };
  const give = useMutation({
    mutationFn: () => unwrap(agentCommands.connectAgentToMeeting(sessionId)),
    ...options,
  });
  const stop = useMutation({
    mutationFn: (id: string) =>
      unwrap(
        agentCommands.updateAgentConnection(id, {
          name: null,
          enabled: false,
          scope: null,
        }),
      ),
    ...options,
  });

  const cli = statusQuery.data;
  const installed = cli?.state === "installed";
  const setup =
    connection.data && installed
      ? buildConnectionMcpSetup(cli.installPath, connection.data.id)
      : null;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            <Trans>Give an agent access to this meeting</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              For an agent on this computer that uses MCP. One already connected
              to Librelog also keeps the access it has.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <Ticks
          items={[
            <Trans>
              It reads this meeting's notes, transcript with short audio of its
              unclear parts, people and next steps, and no other meeting.
            </Trans>,
            <Trans>
              If the meeting has no summary, it may propose the first one. You
              add it to the note or decline it.
            </Trans>,
            <Trans>It changes nothing else.</Trans>,
          ]}
        />
        {connection.isError && (
          <p role="alert" className="text-destructive text-xs">
            {localizeExternalMessage(connection.error.message)}
          </p>
        )}
        {setup && (
          <div className="flex min-w-0 flex-col gap-2">
            <span className="text-sm font-medium">
              <Trans>Command for Claude Code</Trans>
            </span>
            <CopyField value={setup.claudeCode} message={t`Command copied`} />
            <p className="text-muted-foreground text-xs">
              <Trans>
                For any other agent, copy the config into its MCP settings.
              </Trans>
            </p>
          </div>
        )}
        {cli && !installed && (
          <p className="text-muted-foreground text-xs">
            <Trans>
              Agents connect through the Librelog CLI, which is not installed
              yet.
            </Trans>
          </p>
        )}
        <DialogFooter>
          {connection.data && (
            <Button
              type="button"
              variant="ghost"
              className="text-danger"
              disabled={stop.isPending}
              onClick={() => stop.mutate(connection.data!.id)}
            >
              <Trans>Stop access</Trans>
            </Button>
          )}
          {!installed ? (
            <Button
              type="button"
              disabled={
                !cli?.supported ||
                cli.state === "resource_missing" ||
                cli.state === "conflict" ||
                installMutation.isPending
              }
              onClick={() => installMutation.mutate()}
            >
              {installMutation.isPending && (
                <CircleNotch className="size-3.5 animate-spin" />
              )}
              <Trans>Install the CLI</Trans>
            </Button>
          ) : setup ? (
            <Button
              type="button"
              onClick={() =>
                void copyText(setup.configuration, t`MCP configuration copied`)
              }
            >
              <Copy className="size-3.5" />
              <Trans>Copy config</Trans>
            </Button>
          ) : (
            <Button
              type="button"
              disabled={!connection.isSuccess || give.isPending}
              onClick={() => give.mutate()}
            >
              <Trans>Give access</Trans>
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
