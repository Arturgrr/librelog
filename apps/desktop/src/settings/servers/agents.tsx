import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands,
  type Connection,
  type McpApproval,
  type McpClient,
  type ServerSettings,
} from "@anlg/plugin-server";
import { Cpu, Link } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  isServerAdmin,
  serverRequest,
  timeAgo,
  unwrap,
  useConnections,
  useServerGet,
  useServerMutation,
} from "./api";
import { CopyField, DataTable, ServerSection, StatusBadge, Ticks } from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";

export function SettingsAgents() {
  const { data: connections = [] } = useConnections();
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const connection =
    connections.find((c) => c.id === selectedId) ?? connections[0] ?? null;

  return (
    <div className="flex flex-col gap-8">
      <div className="flex flex-col gap-2">
        <SettingsPageTitle title={<Trans>Agents (MCP)</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Let agents like Claude read your notes, transcripts and recordings
            through the server, even with this computer turned off.
          </Trans>
        </p>
      </div>
      {!connection ? (
        <p className="text-muted-foreground text-sm">
          <Trans>Add a server in Settings → Servers first.</Trans>
        </p>
      ) : (
        <AgentsFor
          key={connection.id}
          connection={connection}
          connections={connections}
          onSelect={setSelectedId}
        />
      )}
    </div>
  );
}

function AgentsFor({
  connection,
  connections,
  onSelect,
}: {
  connection: Connection;
  connections: Connection[];
  onSelect: (id: string) => void;
}) {
  const { t } = useLingui();
  const admin = isServerAdmin(connection);
  const settings = useServerGet<ServerSettings>(
    connection.id,
    admin ? "/v1/settings" : null,
  );
  const clients = useServerGet<McpClient[]>(connection.id, "/v1/mcp/clients");
  const approvals = useServerGet<McpApproval[]>(
    connection.id,
    "/v1/mcp/approvals",
    { refetchInterval: 5_000 },
  );
  const update = useServerMutation<Partial<ServerSettings>>(
    connection.id,
    (body) => ({ method: "PATCH", path: "/v1/settings", body }),
  );
  const revoke = useServerMutation<string>(
    connection.id,
    (id) => ({ method: "DELETE", path: `/v1/mcp/clients/${id}` }),
    { success: t`Access revoked` },
  );
  const [claimed, setClaimed] = useState<McpApproval | null>(null);
  const claim = useMutation({
    mutationFn: async (code: string) =>
      unwrap(await commands.claimMcp(connection.id, code.trim().toUpperCase())),
    onSuccess: (approval) => {
      setClaimed(approval);
      form.reset();
    },
    onError: (error) => toast.error(error.message),
  });
  const form = useForm({
    defaultValues: { code: "" },
    onSubmit: ({ value }) => {
      if (value.code.trim()) claim.mutate(value.code);
    },
  });
  const pending = claimed ?? approvals.data?.[0] ?? null;

  return (
    <>
      <ServerSection title={<Trans>Address</Trans>}>
        {connections.length > 1 && (
          <SettingRow title={<Trans>Server</Trans>}>
            {(labelProps) => (
              <Select value={connection.id} onValueChange={onSelect}>
                <SelectTrigger
                  {...labelProps}
                  className={SETTING_CONTROL_CLASS}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {connections.map((c) => (
                    <SelectItem key={c.id} value={c.id}>
                      {c.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          </SettingRow>
        )}
        <CopyField
          icon={<Link className="text-muted-foreground size-3.5" />}
          value={`${connection.url.replace(/\/+$/, "")}/mcp`}
          message={t`MCP address copied`}
        />
        <p className="text-muted-foreground text-xs">
          <Trans>
            Add this address to your agent as a remote MCP server. It opens a
            page with a code; type that code below to approve it.
          </Trans>
        </p>
        {admin && settings.data && (
          <SettingSwitchRow
            title={<Trans>Allow on the private network without approval</Trans>}
            description={
              <Trans>
                Paired devices on the same Tailscale or LAN connect directly,
                read only.
              </Trans>
            }
            checked={settings.data.mcpPrivateNetwork}
            onChange={(mcpPrivateNetwork) =>
              update.mutate({ mcpPrivateNetwork })
            }
          />
        )}
      </ServerSection>

      <ServerSection title={<Trans>Approve an agent</Trans>}>
        <form
          className="flex gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            void form.handleSubmit();
          }}
        >
          <form.Field name="code">
            {(field) => (
              <Input
                className="h-7 max-w-48 font-mono tracking-widest uppercase"
                placeholder="ABCD-1234"
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            )}
          </form.Field>
          <Button type="submit" variant="outline" disabled={claim.isPending}>
            <Trans>Continue</Trans>
          </Button>
        </form>
      </ServerSection>

      <ServerSection title={<Trans>Approved clients</Trans>}>
        <DataTable
          head={[t`Client`, t`Access`, t`Last used`, ""]}
          empty={<Trans>No agent has access yet.</Trans>}
          rows={(clients.data ?? [])
            .filter((client) => client.approved)
            .map((client) => ({
              key: client.id,
              cells: [
                <span className="flex items-center gap-2 font-medium">
                  <Cpu className="size-4" />
                  {client.name}
                </span>,
                <StatusBadge tone="neutral">
                  {client.scopes.includes("write") ? (
                    <Trans>Read and write</Trans>
                  ) : (
                    <Trans>Read only</Trans>
                  )}
                </StatusBadge>,
                timeAgo(client.lastUsedAt),
                <Button
                  variant="ghost"
                  size="sm"
                  className="text-danger"
                  onClick={() => revoke.mutate(client.id)}
                >
                  <Trans>Revoke</Trans>
                </Button>,
              ],
            }))}
        />
      </ServerSection>

      <ServerSection title={<Trans>Tools agents get</Trans>}>
        <p className="text-muted-foreground text-sm">
          <Trans>
            Spaces · Notes · Transcripts · Search by words and by meaning ·
            Folders · Export. Encrypted spaces stay unreadable to agents.
          </Trans>
        </p>
      </ServerSection>

      <McpApprovalDialog
        connection={connection}
        approval={pending}
        onDone={() => setClaimed(null)}
      />
    </>
  );
}

function McpApprovalDialog({
  connection,
  approval,
  onDone,
}: {
  connection: Connection;
  approval: McpApproval | null;
  onDone: () => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const decide = useMutation({
    mutationFn: (approve: boolean) =>
      serverRequest(
        connection.id,
        "POST",
        `/v1/mcp/approvals/${approval!.id}`,
        { approve, scopes: ["read", "mcp"] },
      ),
    onSuccess: (_, approve) => {
      void queryClient.invalidateQueries({
        queryKey: ["servers", connection.id],
      });
      if (approve) toast.success(t`Approved. Go back to your agent.`);
      onDone();
    },
    onError: (error) => toast.error(error.message),
  });

  return (
    <Dialog
      open={approval !== null}
      onOpenChange={(open) => {
        if (!open && !decide.isPending) decide.mutate(false);
      }}
    >
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            <Trans>
              {approval?.clientName} wants to access {connection.name}
            </Trans>
          </DialogTitle>
        </DialogHeader>
        <div className="flex items-center gap-3">
          <Cpu className="size-6" />
          <div className="flex flex-col">
            <span className="text-sm font-medium">{approval?.clientName}</span>
            <span className="text-muted-foreground font-mono text-xs">
              {approval?.userCode}
            </span>
          </div>
        </div>
        <Ticks
          items={[
            t`Read only: it can list, search and read your notes and transcripts.`,
            t`Only spaces without encryption.`,
            t`You can revoke it here at any time.`,
          ]}
        />
        <p className="text-muted-foreground text-xs">
          <Trans>
            Don't recognize this request? Decline. Nothing is allowed without
            your approval here.
          </Trans>
        </p>
        <DialogFooter>
          <Button
            variant="ghost"
            disabled={decide.isPending}
            onClick={() => decide.mutate(false)}
          >
            <Trans>Decline</Trans>
          </Button>
          <Button
            disabled={decide.isPending}
            onClick={() => decide.mutate(true)}
          >
            <Trans>Approve</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
