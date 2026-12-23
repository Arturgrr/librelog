import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands,
  type Connection,
  type McpActivity,
  type McpApproval,
  type McpClient,
  type McpScope,
  type ServerSettings,
  type Space,
} from "@anlg/plugin-server";
import { Cpu, Link } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";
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
import { Switch } from "@anlg/ui/components/ui/switch";
import { toast } from "@anlg/ui/components/ui/toast";

import { AgentHistory } from "./agent-history";
import {
  type AgentAccess,
  AgentAccessDialog,
  AgentAccessEditor,
  accessIsComplete,
  NO_ACCESS,
  useAccessSummary,
} from "./agent-scope";
import {
  isServerAdmin,
  serverRequest,
  timeAgo,
  unwrap,
  useConnections,
  useServerGet,
  useServerMutation,
} from "./api";
import { CopyField, DataTable, ServerSection } from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";

function accessOf(scope: McpScope | null): AgentAccess | null {
  if (!scope) return null;
  return {
    allMeetings: scope.allMeetings ?? false,
    folders: scope.folders ?? [],
    tags: scope.tags ?? [],
    annotations: scope.annotations ?? false,
    writeNotes: scope.writeNotes ?? false,
  };
}

/** The spaces an agent reads: the server opens only those without encryption. */
function SpacePicker({
  spaces,
  value,
  onChange,
}: {
  spaces: Space[];
  value: string[];
  onChange: (value: string[]) => void;
}) {
  if (spaces.length === 0) {
    return (
      <p className="text-muted-foreground text-xs">
        <Trans>
          Agents read only spaces without end-to-end encryption, and this server
          has none. Create one in Settings → Spaces.
        </Trans>
      </p>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      <span className="text-sm font-medium">
        <Trans>Spaces</Trans>
      </span>
      {spaces.map((space) => (
        <label key={space.id} className="flex items-center gap-2 text-sm">
          <Checkbox
            checked={value.includes(space.id)}
            onCheckedChange={(checked) =>
              onChange(
                checked === true
                  ? [...value, space.id]
                  : value.filter((id) => id !== space.id),
              )
            }
          />
          {space.name}
        </label>
      ))}
    </div>
  );
}

function defaultSpaces(connection: Connection, spaces: Space[]) {
  const synced = spaces.find((space) => space.id === connection.spaceId);
  const first = synced ?? spaces[0];
  return first ? [first.id] : [];
}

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
            Let agents like Claude reach your notes and annotations through the
            server, from any computer or the cloud, even with this one turned
            off. Agents on this computer are in Settings → Developers.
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
  const spaces = useServerGet<Space[]>(connection.id, "/v1/spaces");
  const readable = (spaces.data ?? []).filter((space) => !space.encrypted);
  const activity = useServerGet<McpActivity[]>(
    connection.id,
    "/v1/mcp/activity?limit=100",
    { refetchInterval: 15_000 },
  );
  const summary = useAccessSummary();
  const [editing, setEditing] = useState<McpClient | null>(null);
  const updateClient = useServerMutation<{
    id: string;
    enabled?: boolean;
    scope?: McpScope;
  }>(connection.id, ({ id, ...body }) => ({
    method: "PATCH",
    path: `/v1/mcp/clients/${encodeURIComponent(id)}`,
    body,
  }));
  const undo = useServerMutation<string>(
    connection.id,
    (id) => ({ method: "POST", path: `/v1/mcp/activity/${id}/undo` }),
    { success: t`Undone` },
  );
  const update = useServerMutation<Partial<ServerSettings>>(
    connection.id,
    (body) => ({ method: "PATCH", path: "/v1/settings", body }),
  );
  const revoke = useServerMutation<string>(
    connection.id,
    (id) => ({
      method: "DELETE",
      path: `/v1/mcp/clients/${encodeURIComponent(id)}`,
    }),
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
                Paired devices on the same Tailscale or LAN connect directly.
                Each one reads nothing until you choose its access.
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

      <ServerSection
        title={<Trans>Connected agents</Trans>}
        description={
          <Trans>Turn one off to pause it without losing what you chose.</Trans>
        }
      >
        <DataTable
          head={[t`Agent`, t`Last used`, t`On`, ""]}
          empty={<Trans>No agent has access yet.</Trans>}
          rows={(clients.data ?? [])
            .filter((client) => client.approved)
            .map((client) => ({
              key: client.id,
              cells: [
                <div className="flex items-start gap-2">
                  <Cpu className="mt-0.5 size-4 shrink-0" />
                  <div className="flex flex-col">
                    <span className="font-medium">{client.name}</span>
                    <span className="text-muted-foreground text-xs">
                      {summary(accessOf(client.scope))}
                    </span>
                  </div>
                </div>,
                <span className="text-xs whitespace-nowrap">
                  {timeAgo(client.lastUsedAt)}
                </span>,
                <Switch
                  aria-label={t`Allow ${client.name}`}
                  checked={client.enabled}
                  onCheckedChange={(enabled) =>
                    updateClient.mutate({ id: client.id, enabled })
                  }
                />,
                <div className="flex justify-end gap-1">
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => setEditing(client)}
                  >
                    <Trans>Access</Trans>
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    className="text-danger"
                    onClick={() => revoke.mutate(client.id)}
                  >
                    <Trans>Revoke</Trans>
                  </Button>
                </div>,
              ],
            }))}
        />
      </ServerSection>

      <AgentHistory
        entries={(activity.data ?? []).map((entry) => ({
          id: entry.id,
          agent: entry.clientName,
          summary: entry.summary,
          write: entry.kind === "write",
          canUndo: entry.canUndo,
          undone: entry.undoneAt !== null,
          at: entry.createdAt,
        }))}
        undoing={undo.isPending}
        onUndo={(id) => undo.mutate(id)}
      />

      {editing && (
        <ClientAccessDialog
          key={editing.id}
          client={editing}
          connection={connection}
          spaces={readable}
          saving={updateClient.isPending}
          onClose={() => setEditing(null)}
          onSave={(scope) =>
            updateClient.mutate(
              { id: editing.id, scope },
              { onSuccess: () => setEditing(null) },
            )
          }
        />
      )}

      {pending && spaces.data && (
        <McpApprovalDialog
          key={pending.id}
          connection={connection}
          approval={pending}
          spaces={readable}
          onDone={() => setClaimed(null)}
        />
      )}
    </>
  );
}

function ClientAccessDialog({
  client,
  connection,
  spaces,
  saving,
  onSave,
  onClose,
}: {
  client: McpClient;
  connection: Connection;
  spaces: Space[];
  saving: boolean;
  onSave: (scope: McpScope) => void;
  onClose: () => void;
}) {
  const [spaceIds, setSpaceIds] = useState(
    client.scope?.spaceIds ?? defaultSpaces(connection, spaces),
  );
  return (
    <AgentAccessDialog
      name={client.name}
      access={accessOf(client.scope)}
      saving={saving}
      complete={spaceIds.length > 0}
      extra={
        <SpacePicker spaces={spaces} value={spaceIds} onChange={setSpaceIds} />
      }
      onSave={(access) => onSave({ ...access, spaceIds })}
      onClose={onClose}
    />
  );
}

function McpApprovalDialog({
  connection,
  approval,
  spaces,
  onDone,
}: {
  connection: Connection;
  approval: McpApproval;
  spaces: Space[];
  onDone: () => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const [spaceIds, setSpaceIds] = useState(() =>
    defaultSpaces(connection, spaces),
  );
  const [access, setAccess] = useState(NO_ACCESS);
  const decide = useMutation({
    mutationFn: (approve: boolean) =>
      serverRequest(connection.id, "POST", `/v1/mcp/approvals/${approval.id}`, {
        approve,
        scopes: access.writeNotes ? ["read", "write", "mcp"] : ["read", "mcp"],
        scope: approve ? { ...access, spaceIds } : null,
      }),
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
      open
      onOpenChange={(open) => {
        if (!open && !decide.isPending) decide.mutate(false);
      }}
    >
      <DialogContent className="max-h-[85vh] max-w-md overflow-y-auto">
        <DialogHeader>
          <DialogTitle>
            <Trans>
              {approval.clientName} wants to access {connection.name}
            </Trans>
          </DialogTitle>
        </DialogHeader>
        <div className="flex items-center gap-3">
          <Cpu className="size-6" />
          <div className="flex flex-col">
            <span className="text-sm font-medium">{approval.clientName}</span>
            <span className="text-muted-foreground font-mono text-xs">
              {approval.userCode}
            </span>
          </div>
        </div>
        <p className="text-muted-foreground text-sm">
          <Trans>
            Choose what it can access. It never sees anything outside this
            choice, and you can change it or turn it off here at any time.
          </Trans>
        </p>
        <SpacePicker spaces={spaces} value={spaceIds} onChange={setSpaceIds} />
        <AgentAccessEditor value={access} onChange={setAccess} />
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
            disabled={
              decide.isPending ||
              spaceIds.length === 0 ||
              !accessIsComplete(access)
            }
            onClick={() => decide.mutate(true)}
          >
            <Trans>Approve</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
