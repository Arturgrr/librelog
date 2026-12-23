import { t } from "@lingui/core/macro";
import { Trans } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";

import { commands as localApi } from "@anlg/plugin-local-api";
import { Copy } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { copyText } from "./clipboard";

import { useSetSettingValue, useSettingsReady } from "~/settings/queries";
import { unwrap } from "~/settings/servers/api";
import { CopyField } from "~/settings/servers/ui";
import { SettingSwitchRow } from "~/settings/setting-row";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";

const STATUS_KEY = ["mcp-server", "status"] as const;
const TOKEN_KEY = ["mcp-server", "token"] as const;

// Starts, restarts and stops the server one change at a time, in order.
let serverChange: Promise<unknown> = Promise.resolve();

function changeServer(port: number | null) {
  serverChange = serverChange
    .then(async () => {
      const result =
        port === null
          ? await localApi.stopMcpServer()
          : await localApi.startMcpServer(port);
      if (result.status === "error") toast.error(result.error);
    })
    .catch(console.error);
  return serverChange;
}

/** Runs the MCP server over HTTP while it is on in Settings. */
export function McpServerLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("mcp_http_enabled");
  if (!settingsReady || !enabled) return null;
  return <RunningMcpServer />;
}

function RunningMcpServer() {
  const queryClient = useQueryClient();
  const port = useConfigValue("mcp_http_port");
  const refresh = () => queryClient.invalidateQueries({ queryKey: STATUS_KEY });

  // The server is outside React and follows the port.
  useEffect(() => {
    void changeServer(port).then(() =>
      queryClient.invalidateQueries({ queryKey: STATUS_KEY }),
    );
  }, [port, queryClient]);
  useMountEffect(() => () => {
    void changeServer(null).then(refresh);
  });
  return null;
}

export function buildHttpMcpConfiguration(url: string, token: string) {
  return JSON.stringify(
    {
      mcpServers: {
        librelog: {
          type: "http",
          url,
          headers: { Authorization: `Bearer ${token}` },
        },
      },
    },
    null,
    2,
  );
}

export function McpServerSection() {
  const enabled = useConfigValue("mcp_http_enabled");
  const setEnabled = useSetSettingValue("mcp_http_enabled");
  // Its sandbox runs no other program, the CLI included.
  if (isAppStoreBuild()) return null;

  return (
    <section className="flex flex-col gap-4">
      <h2 className="font-sans text-lg font-semibold">{t`MCP over HTTP`}</h2>
      <SettingSwitchRow
        id="mcp-http"
        title={t`Serve MCP on this computer`}
        description={t`For agents that take an address instead of a command. Only programs on this computer with the token can connect, web pages can't, and each agent still reads only what you choose under Agents.`}
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && <McpServerDetails />}
    </section>
  );
}

function McpServerDetails() {
  const queryClient = useQueryClient();
  const status = useQuery({
    queryKey: STATUS_KEY,
    queryFn: () => unwrap(localApi.mcpServerStatus()),
    refetchInterval: 5_000,
  });
  const token = useQuery({
    queryKey: TOKEN_KEY,
    queryFn: () => unwrap(localApi.mcpServerToken()),
  });
  const regenerate = useMutation({
    mutationFn: () => unwrap(localApi.regenerateMcpServerToken()),
    onSuccess: (next) => {
      queryClient.setQueryData(TOKEN_KEY, next);
      toast.success(
        t`New token in use. Agents with the old one need the new one.`,
      );
    },
    onError: (error) => toast.error(error.message),
  });
  const url = status.data?.url;

  return (
    <div className="flex flex-col gap-3">
      {status.data?.error ? (
        <p className="text-destructive text-xs">{status.data.error}</p>
      ) : url ? (
        <CopyField value={url} />
      ) : (
        <p className="text-muted-foreground text-xs">
          <Trans>Starting…</Trans>
        </p>
      )}
      {token.error ? (
        <p className="text-destructive text-xs">{token.error.message}</p>
      ) : (
        <CopyField value={token.data ?? "…"} />
      )}
      <div className="flex flex-wrap items-end gap-2">
        <PortField />
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={!url || !token.data}
          onClick={() =>
            void copyText(
              buildHttpMcpConfiguration(url!, token.data!),
              t`MCP configuration copied`,
            )
          }
        >
          <Copy className="size-3.5" />
          <Trans>Copy config</Trans>
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={regenerate.isPending}
          onClick={() => regenerate.mutate()}
        >
          <Trans>Regenerate token</Trans>
        </Button>
      </div>
    </div>
  );
}

function PortField() {
  const port = useConfigValue("mcp_http_port");
  const setPort = useSetSettingValue("mcp_http_port");
  const form = useForm({
    defaultValues: { port: String(port) },
    onSubmit: ({ value }) => setPort(Number(value.port)),
  });

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <form.Field
        name="port"
        validators={{
          onChange: ({ value }) => {
            const number = Number(value);
            return Number.isInteger(number) && number >= 1024 && number <= 65535
              ? undefined
              : t`Use a port from 1024 to 65535.`;
          },
        }}
      >
        {(field) => (
          <label className="flex flex-col gap-1 text-sm font-medium">
            <Trans>Port</Trans>
            <Input
              className="h-7 w-32"
              inputMode="numeric"
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => void form.handleSubmit()}
            />
            {field.state.meta.errors[0] && (
              <span className="text-destructive text-xs font-normal">
                {field.state.meta.errors[0]}
              </span>
            )}
          </label>
        )}
      </form.Field>
    </form>
  );
}
