import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useState } from "react";

import type {
  ApiToken,
  Connection,
  CreatedApiToken,
  CreatedWebhook,
  Destination,
  DestinationKind,
  Space,
  Webhook,
  WebhookEvent,
} from "@anlg/plugin-server";
import { Key, Plus } from "@anlg/ui/components/icons";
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

import {
  formatDate,
  timeAgo,
  useConnections,
  useServerGet,
  useServerMutation,
} from "./api";
import { CopyField, DataTable, ServerSection, StatusBadge } from "./ui";

import { SettingsPageTitle } from "~/settings/page-title";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";

export function SettingsIntegrations() {
  const { data: connections = [] } = useConnections();
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const connection =
    connections.find((c) => c.id === selectedId) ?? connections[0] ?? null;

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title={<Trans>Integrations</Trans>} />
      {!connection ? (
        <p className="text-muted-foreground text-sm">
          <Trans>
            Add a server in Settings → Servers to send events and notes to other
            apps, even with this computer turned off. Local webhooks stay in
            Developers.
          </Trans>
        </p>
      ) : (
        <>
          {connections.length > 1 && (
            <SettingRow title={<Trans>Server</Trans>}>
              {(labelProps) => (
                <Select value={connection.id} onValueChange={setSelectedId}>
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
          <Webhooks key={`w${connection.id}`} connection={connection} />
          <Destinations key={`d${connection.id}`} connection={connection} />
          <Tokens key={`t${connection.id}`} connection={connection} />
        </>
      )}
    </div>
  );
}

function useEventLabel() {
  const { t } = useLingui();
  return (event: WebhookEvent) =>
    ({
      meeting_ended: t`Meeting ended`,
      transcription_completed: t`Transcript ready`,
      summary_completed: t`Summary ready`,
      publication_ready: t`Link published`,
      note_changed: t`Note changed`,
      job_failed: t`Task failed`,
    })[event];
}

const EVENTS: WebhookEvent[] = [
  "meeting_ended",
  "transcription_completed",
  "summary_completed",
  "publication_ready",
  "note_changed",
  "job_failed",
];

function Webhooks({ connection }: { connection: Connection }) {
  const { t } = useLingui();
  const eventLabel = useEventLabel();
  const [creating, setCreating] = useState(false);
  const webhooks = useServerGet<Webhook[]>(connection.id, "/v1/webhooks");
  const test = useServerMutation<string>(
    connection.id,
    (id) => ({ method: "POST", path: `/v1/webhooks/${id}/test` }),
    { success: t`Test event sent` },
  );
  const remove = useServerMutation<string>(connection.id, (id) => ({
    method: "DELETE",
    path: `/v1/webhooks/${id}`,
  }));

  return (
    <ServerSection
      title={<Trans>Server webhooks</Trans>}
      description={
        <Trans>
          Sent by {connection.name}, even with this computer turned off.
        </Trans>
      }
      action={
        <Button variant="outline" size="sm" onClick={() => setCreating(true)}>
          <Plus className="size-3.5" />
          <Trans>New webhook</Trans>
        </Button>
      }
    >
      <DataTable
        head={[t`Address`, t`Events`, t`Last delivery`, ""]}
        empty={<Trans>No webhooks yet.</Trans>}
        rows={(webhooks.data ?? []).map((webhook) => ({
          key: webhook.id,
          cells: [
            <span className="font-mono text-xs break-all">{webhook.url}</span>,
            <span className="text-xs">
              {webhook.events.map(eventLabel).join(", ")}
            </span>,
            webhook.lastError ? (
              <StatusBadge tone="danger">
                <Trans>Failed</Trans>
              </StatusBadge>
            ) : webhook.lastDeliveryAt ? (
              <StatusBadge tone="ok">
                {timeAgo(webhook.lastDeliveryAt)}
              </StatusBadge>
            ) : (
              <span className="text-muted-foreground text-xs">—</span>
            ),
            <div className="flex justify-end gap-1">
              <Button
                variant="outline"
                size="sm"
                onClick={() => test.mutate(webhook.id)}
              >
                <Trans>Test</Trans>
              </Button>
              <Button
                variant="ghost"
                size="sm"
                className="text-danger"
                onClick={() => remove.mutate(webhook.id)}
              >
                <Trans>Delete</Trans>
              </Button>
            </div>,
          ],
        }))}
      />
      <NewWebhookDialog
        open={creating}
        connection={connection}
        onClose={() => setCreating(false)}
      />
    </ServerSection>
  );
}

function NewWebhookDialog({
  open,
  connection,
  onClose,
}: {
  open: boolean;
  connection: Connection;
  onClose: () => void;
}) {
  const eventLabel = useEventLabel();
  const create = useServerMutation<
    { url: string; events: WebhookEvent[] },
    CreatedWebhook
  >(connection.id, (value) => ({
    method: "POST",
    path: "/v1/webhooks",
    body: { url: value.url.trim(), spaceId: null, events: value.events },
  }));
  const test = useServerMutation<string>(connection.id, (id) => ({
    method: "POST",
    path: `/v1/webhooks/${id}/test`,
  }));
  const form = useForm({
    defaultValues: {
      url: "",
      events: ["meeting_ended", "summary_completed"] as WebhookEvent[],
    },
    onSubmit: ({ value }) => create.mutate(value),
  });
  const close = () => {
    create.reset();
    form.reset();
    onClose();
  };
  const created = create.data;

  return (
    <Dialog open={open} onOpenChange={(next) => !next && close()}>
      <DialogContent className="max-w-md">
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void form.handleSubmit();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              <Trans>New webhook</Trans>
            </DialogTitle>
          </DialogHeader>
          <form.Field name="url">
            {(field) => (
              <div className="flex flex-col gap-1.5">
                <label className="text-xs font-medium">
                  <Trans>Address</Trans>
                </label>
                <Input
                  autoFocus
                  disabled={!!created}
                  placeholder="https://"
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                />
              </div>
            )}
          </form.Field>
          <form.Field name="events">
            {(field) => (
              <div className="flex flex-col gap-2">
                <span className="text-xs font-medium">
                  <Trans>Events</Trans>
                </span>
                {EVENTS.map((event) => (
                  <label
                    key={event}
                    className="flex items-center gap-2 text-sm"
                  >
                    <Checkbox
                      disabled={!!created}
                      checked={field.state.value.includes(event)}
                      onCheckedChange={(checked) =>
                        field.handleChange(
                          checked === true
                            ? [...field.state.value, event]
                            : field.state.value.filter((e) => e !== event),
                        )
                      }
                    />
                    {eventLabel(event)}
                  </label>
                ))}
              </div>
            )}
          </form.Field>
          {created && (
            <div className="flex flex-col gap-1.5">
              <span className="text-xs font-medium">
                <Trans>Signing secret (shown once)</Trans>
              </span>
              <CopyField
                icon={<Key className="text-muted-foreground size-3.5" />}
                value={created.secret}
              />
              <p className="text-muted-foreground text-xs">
                <Trans>
                  Each delivery carries the X-Librelog-Signature header
                  (HMAC-SHA256).
                </Trans>
              </p>
            </div>
          )}
          <DialogFooter>
            {created ? (
              <>
                <Button
                  type="button"
                  variant="ghost"
                  disabled={test.isPending}
                  onClick={() => test.mutate(created.webhook.id)}
                >
                  <Trans>Send test</Trans>
                </Button>
                <Button type="button" onClick={close}>
                  <Trans>Done</Trans>
                </Button>
              </>
            ) : (
              <>
                <Button type="button" variant="ghost" onClick={close}>
                  <Trans>Cancel</Trans>
                </Button>
                <Button type="submit" disabled={create.isPending}>
                  <Trans>Save</Trans>
                </Button>
              </>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function Destinations({ connection }: { connection: Connection }) {
  const { t } = useLingui();
  const [kind, setKind] = useState<DestinationKind | null>(null);
  const destinations = useServerGet<Destination[]>(
    connection.id,
    "/v1/destinations",
  );
  const run = useServerMutation<string>(
    connection.id,
    (id) => ({ method: "POST", path: `/v1/destinations/${id}/run` }),
    { success: t`Sending now` },
  );
  const remove = useServerMutation<string>(connection.id, (id) => ({
    method: "DELETE",
    path: `/v1/destinations/${id}`,
  }));
  const list = destinations.data ?? [];
  const items: { kind: DestinationKind; title: string; body: string }[] = [
    {
      kind: "obsidian",
      title: "Obsidian",
      body: t`Copies notes and summaries to a vault folder on the server.`,
    },
    {
      kind: "notion",
      title: "Notion",
      body: t`Creates a page for each note under a page you choose.`,
    },
    {
      kind: "calendar",
      title: t`Calendar`,
      body: t`A calendar feed of your meetings to subscribe to.`,
    },
  ];

  return (
    <ServerSection title={<Trans>Ready-made destinations</Trans>}>
      {items.map((item) => {
        const existing = list.filter((d) => d.kind === item.kind);
        return (
          <div key={item.kind} className="flex flex-col gap-2">
            <SettingRow
              title={item.title}
              description={item.body}
              controlWidth="content"
            >
              {() => (
                <Button variant="outline" onClick={() => setKind(item.kind)}>
                  <Trans>Set up</Trans>
                </Button>
              )}
            </SettingRow>
            {existing.map((destination) => (
              <div
                key={destination.id}
                className="border-border flex flex-col gap-1.5 rounded-md border p-2 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium">{destination.name}</span>
                  <div className="flex gap-1">
                    {destination.kind !== "calendar" && (
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={() => run.mutate(destination.id)}
                      >
                        <Trans>Send now</Trans>
                      </Button>
                    )}
                    <Button
                      variant="ghost"
                      size="sm"
                      className="text-danger"
                      onClick={() => remove.mutate(destination.id)}
                    >
                      <Trans>Remove</Trans>
                    </Button>
                  </div>
                </div>
                {destination.feedUrl && (
                  <CopyField value={destination.feedUrl} />
                )}
                {destination.lastError && (
                  <span className="text-danger">{destination.lastError}</span>
                )}
              </div>
            ))}
          </div>
        );
      })}
      <DestinationDialog
        kind={kind}
        connection={connection}
        onClose={() => setKind(null)}
      />
    </ServerSection>
  );
}

function DestinationDialog({
  kind,
  connection,
  onClose,
}: {
  kind: DestinationKind | null;
  connection: Connection;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const spaces = useServerGet<Space[]>(connection.id, "/v1/spaces");
  const plain = (spaces.data ?? []).filter((space) => !space.encrypted);
  const create = useServerMutation<{
    spaceId: string;
    name: string;
    folder: string;
    token: string;
    parentPageId: string;
  }>(
    connection.id,
    (value) => ({
      method: "POST",
      path: "/v1/destinations",
      body: {
        kind,
        spaceId: value.spaceId,
        name: value.name.trim() || kind,
        config:
          kind === "obsidian"
            ? { folder: value.folder.trim() }
            : kind === "notion"
              ? {
                  token: value.token.trim(),
                  parentPageId: value.parentPageId.trim(),
                }
              : {},
      },
    }),
    { success: t`Destination saved` },
  );
  const form = useForm({
    defaultValues: {
      spaceId: "",
      name: "",
      folder: "",
      token: "",
      parentPageId: "",
    },
    onSubmit: async ({ value }) => {
      await create.mutateAsync({
        ...value,
        spaceId: value.spaceId || plain[0]?.id || "",
      });
      form.reset();
      onClose();
    },
  });
  const field = (
    name: "name" | "folder" | "token" | "parentPageId",
    label: React.ReactNode,
    placeholder?: string,
  ) => (
    <form.Field name={name}>
      {(f) => (
        <div className="flex flex-col gap-1.5">
          <label className="text-xs font-medium">{label}</label>
          <Input
            placeholder={placeholder}
            type={name === "token" ? "password" : "text"}
            value={f.state.value}
            onChange={(event) => f.handleChange(event.target.value)}
          />
        </div>
      )}
    </form.Field>
  );

  return (
    <Dialog open={kind !== null} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-md">
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void form.handleSubmit();
          }}
        >
          <DialogHeader>
            <DialogTitle>
              {kind === "obsidian"
                ? "Obsidian"
                : kind === "notion"
                  ? "Notion"
                  : t`Calendar`}
            </DialogTitle>
          </DialogHeader>
          {plain.length === 0 ? (
            <p className="text-muted-foreground text-sm">
              <Trans>
                Destinations need a space without encryption, because the server
                has to read the notes it sends.
              </Trans>
            </p>
          ) : (
            <>
              <form.Field name="spaceId">
                {(f) => (
                  <Select
                    value={f.state.value || plain[0]!.id}
                    onValueChange={f.handleChange}
                  >
                    <SelectTrigger className="h-7">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {plain.map((space) => (
                        <SelectItem key={space.id} value={space.id}>
                          {space.name}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                )}
              </form.Field>
              {field("name", <Trans>Name</Trans>)}
              {kind === "obsidian" &&
                field(
                  "folder",
                  <Trans>Vault folder on the server</Trans>,
                  "/data/obsidian/Meetings",
                )}
              {kind === "notion" && (
                <>
                  {field("token", <Trans>Notion integration token</Trans>)}
                  {field("parentPageId", <Trans>Parent page ID</Trans>)}
                </>
              )}
            </>
          )}
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={onClose}>
              <Trans>Cancel</Trans>
            </Button>
            <Button
              type="submit"
              disabled={plain.length === 0 || create.isPending}
            >
              <Trans>Save</Trans>
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

const TOKEN_SCOPES = {
  read: ["read"],
  write: ["read", "write"],
  mcp: ["read", "mcp"],
} as const;

function Tokens({ connection }: { connection: Connection }) {
  const { t } = useLingui();
  const tokens = useServerGet<ApiToken[]>(connection.id, "/v1/tokens");
  const create = useServerMutation<
    { name: string; access: keyof typeof TOKEN_SCOPES },
    CreatedApiToken
  >(connection.id, ({ name, access }) => ({
    method: "POST",
    path: "/v1/tokens",
    body: { name, scopes: TOKEN_SCOPES[access], expiresAt: null },
  }));
  const revoke = useServerMutation<string>(connection.id, (id) => ({
    method: "DELETE",
    path: `/v1/tokens/${id}`,
  }));
  const form = useForm({
    defaultValues: { name: "", access: "read" as keyof typeof TOKEN_SCOPES },
    onSubmit: ({ value }) => {
      create.mutate({
        name: value.name.trim() || t`Script`,
        access: value.access,
      });
      form.reset();
    },
  });

  return (
    <ServerSection
      title={<Trans>Personal tokens</Trans>}
      description={
        <Trans>
          Tokens for scripts, backups and agents, sent as a Bearer token to the
          server's API.
        </Trans>
      }
    >
      {(tokens.data ?? []).map((token) => (
        <SettingRow
          key={token.id}
          title={token.name}
          description={t`Created ${formatDate(token.createdAt)} · ${token.scopes.join(", ")} · used ${timeAgo(token.lastUsedAt)}`}
          controlWidth="content"
        >
          {() => (
            <Button
              variant="ghost"
              className="text-danger"
              onClick={() => revoke.mutate(token.id)}
            >
              <Trans>Revoke</Trans>
            </Button>
          )}
        </SettingRow>
      ))}
      <form
        className="flex gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void form.handleSubmit();
        }}
      >
        <form.Field name="name">
          {(field) => (
            <Input
              className="h-7 max-w-60"
              placeholder={t`Backup script`}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
        <form.Field name="access">
          {(field) => (
            <Select
              value={field.state.value}
              onValueChange={(value) =>
                field.handleChange(value as keyof typeof TOKEN_SCOPES)
              }
            >
              <SelectTrigger className="h-7 w-40">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="read">{t`Read only`}</SelectItem>
                <SelectItem value="write">{t`Read and write`}</SelectItem>
                <SelectItem value="mcp">{t`Read and MCP`}</SelectItem>
              </SelectContent>
            </Select>
          )}
        </form.Field>
        <Button type="submit" variant="outline" size="sm">
          <Key className="size-3.5" />
          <Trans>Generate token</Trans>
        </Button>
      </form>
      {create.data && (
        <div className="flex flex-col gap-1.5">
          <p className="text-muted-foreground text-xs">
            <Trans>Copy this token now. It is shown only once.</Trans>
          </p>
          <CopyField value={create.data.token} />
        </div>
      )}
    </ServerSection>
  );
}
