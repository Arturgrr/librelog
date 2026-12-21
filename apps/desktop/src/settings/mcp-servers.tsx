import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { commands as agentCommands } from "@anlg/plugin-agent";
import { Plus, Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";
import { Input } from "@anlg/ui/components/ui/input";
import { Switch } from "@anlg/ui/components/ui/switch";
import { Textarea } from "@anlg/ui/components/ui/textarea";
import { cn } from "@anlg/utils";

import {
  type McpServer,
  parseKeyValueLines,
  splitCommandLine,
} from "~/chat/mcp/servers";
import {
  listMcpTools,
  mcpToolsQueryKey,
  useMcpServers,
} from "~/chat/mcp/use-mcp-tools";
import { useSetSettingValue } from "~/settings/queries";
import { id } from "~/shared/utils";

export function McpServers() {
  const servers = useMcpServers();
  const setStored = useSetSettingValue("chat_mcp_servers");
  const [adding, setAdding] = useState(false);
  const store = (next: McpServer[]) => setStored(JSON.stringify(next));
  const update = (server: McpServer) =>
    store(servers.map((other) => (other.id === server.id ? server : other)));
  const disconnect = (serverId: string) =>
    void agentCommands.mcpDisconnect(serverId);

  const importServers = useMutation({
    mutationFn: async () => {
      const result = await agentCommands.mcpImportServers();
      if (result.status === "error") throw new Error(result.error);
      const known = new Set(servers.map((server) => server.id));
      const added = result.data
        .filter(({ server }) => !known.has(server.id))
        .map(
          ({ server }): McpServer => ({
            ...server,
            enabled: false,
            ask: "writes",
            disabledTools: [],
          }),
        );
      if (added.length > 0) store([...servers, ...added]);
      return added.length;
    },
  });

  return (
    <section className="flex flex-col gap-4" data-setting-id="mcp-servers">
      <div>
        <h2 className="font-sans text-lg font-semibold">
          <Trans>MCP servers</Trans>
        </h2>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Let the chat use tools from your own MCP servers. A command runs on
            this computer with your permissions, so add only servers you trust.
            Servers start turned off, and the chat asks before a tool that can
            change something.
          </Trans>
        </p>
      </div>
      <ul className="flex flex-col gap-2">
        {servers.map((server) => (
          <ServerRow
            key={server.id}
            server={server}
            onChange={(next) => {
              if (!next.enabled) disconnect(server.id);
              update(next);
            }}
            onDelete={() => {
              disconnect(server.id);
              store(servers.filter((other) => other.id !== server.id));
            }}
          />
        ))}
      </ul>
      {adding ? (
        <ServerForm
          onCancel={() => setAdding(false)}
          onSave={(server) => {
            store([...servers, server]);
            setAdding(false);
          }}
        />
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => setAdding(true)}
          >
            <Plus className="size-3.5" aria-hidden="true" />
            <Trans>Add server</Trans>
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={importServers.isPending}
            onClick={() => importServers.mutate()}
          >
            <Trans>Import from Codex and Claude Code</Trans>
          </Button>
          {importServers.isSuccess ? (
            <span className="text-muted-foreground text-xs">
              {importServers.data === 0 ? (
                <Trans>No new servers found.</Trans>
              ) : (
                <Trans>Added {importServers.data}, turned off.</Trans>
              )}
            </span>
          ) : null}
          {importServers.isError ? (
            <span className="text-danger text-xs">
              {importServers.error.message}
            </span>
          ) : null}
        </div>
      )}
    </section>
  );
}

function ServerRow({
  server,
  onChange,
  onDelete,
}: {
  server: McpServer;
  onChange: (server: McpServer) => void;
  onDelete: () => void;
}) {
  const { t } = useLingui();
  const tools = useQuery({
    queryKey: mcpToolsQueryKey(server),
    queryFn: () => listMcpTools(server),
    enabled: server.enabled,
    staleTime: 5 * 60_000,
    retry: false,
  });
  const target =
    server.transport.kind === "stdio"
      ? [server.transport.command, ...(server.transport.args ?? [])].join(" ")
      : server.transport.url;

  return (
    <li className="border-border flex flex-col gap-2 rounded-md border px-3 py-2">
      <div className="flex items-start gap-2">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="text-sm font-medium">{server.name}</span>
          <span className="text-muted-foreground truncate font-mono text-xs">
            {target}
          </span>
        </div>
        <Switch
          aria-label={t`Use ${server.name} in the chat`}
          checked={server.enabled}
          onCheckedChange={(enabled) => onChange({ ...server, enabled })}
        />
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="size-7"
          aria-label={t`Remove ${server.name}`}
          onClick={onDelete}
        >
          <Trash className="size-3.5" />
        </Button>
      </div>
      {server.enabled ? (
        <div className="flex flex-col gap-2">
          <label className="flex items-center gap-2 text-xs">
            <Checkbox
              checked={server.ask === "always"}
              onCheckedChange={(checked) =>
                onChange({ ...server, ask: checked ? "always" : "writes" })
              }
            />
            <Trans>
              Ask before every call, also for tools the server marks read-only
            </Trans>
          </label>
          {tools.isPending ? (
            <span className="text-muted-foreground text-xs">
              <Trans>Connecting…</Trans>
            </span>
          ) : tools.isError ? (
            <span className="text-danger text-xs">{tools.error.message}</span>
          ) : (
            <ul className="flex flex-col gap-1">
              {tools.data.map((tool) => (
                <li key={tool.name}>
                  <label className="flex items-start gap-2 text-xs">
                    <Checkbox
                      checked={!server.disabledTools.includes(tool.name)}
                      onCheckedChange={(checked) =>
                        onChange({
                          ...server,
                          disabledTools: checked
                            ? server.disabledTools.filter(
                                (name) => name !== tool.name,
                              )
                            : [...server.disabledTools, tool.name],
                        })
                      }
                    />
                    <span className="flex flex-col">
                      <span className="font-medium">
                        {tool.title ?? tool.name}
                        {tool.read_only ? null : (
                          <span className="text-muted-foreground font-normal">
                            {" "}
                            <Trans>(asks first)</Trans>
                          </span>
                        )}
                      </span>
                      {tool.description ? (
                        <span className="text-muted-foreground line-clamp-2">
                          {tool.description}
                        </span>
                      ) : null}
                    </span>
                  </label>
                </li>
              ))}
            </ul>
          )}
        </div>
      ) : null}
    </li>
  );
}

function ServerForm({
  onSave,
  onCancel,
}: {
  onSave: (server: McpServer) => void;
  onCancel: () => void;
}) {
  const { t } = useLingui();
  const form = useForm({
    defaultValues: {
      name: "",
      kind: "stdio" as "stdio" | "http",
      target: "",
      extra: "",
    },
    onSubmit: ({ value }) => {
      const extra = parseKeyValueLines(value.extra);
      const [command, ...args] = splitCommandLine(value.target);
      onSave({
        id: id(),
        name: value.name.trim(),
        enabled: false,
        ask: "writes",
        disabledTools: [],
        transport:
          value.kind === "stdio"
            ? { kind: "stdio", command, args, env: extra }
            : { kind: "http", url: value.target.trim(), headers: extra },
      });
    },
  });

  return (
    <form
      className="border-border flex flex-col gap-3 rounded-md border p-3"
      onSubmit={(event) => {
        event.preventDefault();
        void form.handleSubmit();
      }}
    >
      <form.Field
        name="name"
        validators={{
          onSubmit: ({ value }) =>
            value.trim() ? undefined : t`Give it a name.`,
        }}
      >
        {(field) => (
          <div className="flex flex-col gap-1">
            <Input
              aria-label={t`Name`}
              placeholder={t`Name, such as Linear`}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
            {field.state.meta.errors[0] ? (
              <span className="text-danger text-xs">
                {String(field.state.meta.errors[0])}
              </span>
            ) : null}
          </div>
        )}
      </form.Field>
      <form.Field name="kind">
        {(field) => (
          <div className="flex gap-1" role="radiogroup">
            {(["stdio", "http"] as const).map((kind) => (
              <Button
                key={kind}
                type="button"
                size="sm"
                role="radio"
                aria-checked={field.state.value === kind}
                variant={field.state.value === kind ? "default" : "outline"}
                className={cn(["h-7"])}
                onClick={() => field.handleChange(kind)}
              >
                {kind === "stdio" ? <Trans>Command</Trans> : <Trans>URL</Trans>}
              </Button>
            ))}
          </div>
        )}
      </form.Field>
      <form.Subscribe selector={(state) => state.values.kind}>
        {(kind) => (
          <>
            <form.Field
              name="target"
              validators={{
                onSubmit: ({ value }) =>
                  !value.trim()
                    ? kind === "stdio"
                      ? t`Write the command.`
                      : t`Write the URL.`
                    : kind === "http" && !/^https?:\/\//i.test(value.trim())
                      ? t`The URL starts with http:// or https://.`
                      : undefined,
              }}
            >
              {(field) => (
                <div className="flex flex-col gap-1">
                  <Input
                    aria-label={kind === "stdio" ? t`Command` : t`URL`}
                    className="font-mono"
                    placeholder={
                      kind === "stdio"
                        ? "npx -y @modelcontextprotocol/server-everything"
                        : "https://example.com/mcp"
                    }
                    value={field.state.value}
                    onChange={(event) => field.handleChange(event.target.value)}
                  />
                  {field.state.meta.errors[0] ? (
                    <span className="text-danger text-xs">
                      {String(field.state.meta.errors[0])}
                    </span>
                  ) : null}
                </div>
              )}
            </form.Field>
            <form.Field name="extra">
              {(field) => (
                <Textarea
                  aria-label={
                    kind === "stdio"
                      ? t`Environment variables`
                      : t`HTTP headers`
                  }
                  className="font-mono text-xs"
                  placeholder={
                    kind === "stdio"
                      ? t`Environment variables, one per line: API_KEY=…`
                      : t`Headers, one per line: Authorization: Bearer …`
                  }
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                />
              )}
            </form.Field>
          </>
        )}
      </form.Subscribe>
      <div className="flex justify-end gap-2">
        <Button type="button" variant="outline" size="sm" onClick={onCancel}>
          <Trans>Cancel</Trans>
        </Button>
        <Button type="submit" size="sm">
          <Trans>Add</Trans>
        </Button>
      </div>
    </form>
  );
}
