import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands,
  type Connection,
  type Model,
  type Space,
} from "@anlg/plugin-server";
import { Check, Cloud, HardDrive } from "@anlg/ui/components/icons";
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
import { cn } from "@anlg/utils";

import { serverRequest, unwrap, useConnections, useServerGet } from "./api";
import { Ticks } from "./ui";

import { setAiProvider, useAiProvider } from "~/settings/providers";
import { useSetSettingValues } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { useTeams } from "~/spaces/queries";

// The server speaks OpenAI's API under /openai/v1, so the app reaches it
// through the providers it already has for that.
const PROVIDER = { stt: "openai_compatible", llm: "custom" } as const;

/** "Server: <name>" choices above the transcription and AI provider lists. */
export function ServerProviderCards({ type }: { type: "stt" | "llm" }) {
  const { data = [] } = useConnections();
  // What Settings chooses is for everything personal, so a company's server
  // is no choice here: its models handle that company's notes on their own.
  const connections = data.filter(({ personal }) => personal !== false);
  const teams = useTeams();
  const currentProvider = useConfigValue(
    type === "stt" ? "current_stt_provider" : "current_llm_provider",
  );
  const config = useAiProvider(type, PROVIDER[type]);
  if (connections.length === 0 && teams.length === 0) return null;
  const selectedUrl =
    currentProvider === PROVIDER[type] ? config?.base_url : undefined;

  return (
    <div className="flex flex-col gap-2">
      {connections.map((connection) => (
        <ServerCard
          key={connection.id}
          type={type}
          connection={connection}
          selected={
            !!selectedUrl &&
            selectedUrl.startsWith(connection.url.replace(/\/+$/, ""))
          }
        />
      ))}
      {teams.map((team) => (
        <p key={team.spaceId} className="text-muted-foreground text-xs">
          {team.models === "team" ? (
            <Trans>
              Notes in {team.name} use the company's models. Change it in
              Settings → Spaces.
            </Trans>
          ) : (
            <Trans>
              Notes in {team.name} use the model chosen here. Change it in
              Settings → Spaces.
            </Trans>
          )}
        </p>
      ))}
    </div>
  );
}

function ServerCard({
  type,
  connection,
  selected,
}: {
  type: "stt" | "llm";
  connection: Connection;
  selected: boolean;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const setSettingValues = useSetSettingValues();
  const [asking, setAsking] = useState(false);
  const models = useServerGet<Model[]>(connection.id, "/v1/models");
  const space = useServerGet<Space>(
    connection.id,
    connection.spaceId ? `/v1/spaces/${connection.spaceId}` : null,
  );
  const kind = type === "stt" ? "transcription" : "llm";
  const model = models.data?.find((m) => m.kind === kind && m.inUse);
  const needsConsent = !!space.data?.encrypted && !space.data.processingAllowed;
  const use = useMutation({
    mutationFn: async (allow: boolean) => {
      if (allow && connection.spaceId) {
        await serverRequest(
          connection.id,
          "PATCH",
          `/v1/spaces/${connection.spaceId}`,
          { name: null, processingAllowed: true, ownerUserId: null },
        );
      }
      const endpoint = await unwrap(await commands.aiEndpoint(connection.id));
      await setAiProvider(type, PROVIDER[type], {
        base_url: endpoint.baseUrl,
        api_key: endpoint.apiKey,
      });
      setSettingValues(
        type === "stt"
          ? {
              current_stt_provider: PROVIDER.stt,
              current_stt_model: model?.id ?? "default",
            }
          : {
              current_llm_provider: PROVIDER.llm,
              current_llm_model: model?.id ?? "default",
            },
      );
    },
    onSuccess: () => {
      setAsking(false);
      void queryClient.invalidateQueries({ queryKey: ["servers"] });
      toast.success(t`Now using ${connection.name}`);
    },
    onError: (error) => toast.error(error.message),
  });
  const Icon = connection.kind === "cloud" ? Cloud : HardDrive;

  return (
    <>
      <button
        type="button"
        disabled={!model || use.isPending}
        onClick={() => (needsConsent ? setAsking(true) : use.mutate(false))}
        className={cn([
          "border-border flex items-start gap-3 rounded-md border p-3 text-left",
          selected ? "border-foreground" : "hover:bg-hover",
          !model && "opacity-60",
        ])}
      >
        <Icon className="mt-0.5 size-4 shrink-0" />
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="text-sm font-medium">
            <Trans>Server: {connection.name}</Trans>
          </span>
          <span className="text-muted-foreground text-xs">
            {model
              ? `${model.name} · ${model.executor === "run_pod" ? "RunPod" : t`on the server`}`
              : type === "stt"
                ? t`This server has no transcription model yet.`
                : t`This server has no language model yet.`}
            {needsConsent && ` · ${t`encrypted space asks permission`}`}
          </span>
        </span>
        {selected && <Check className="size-4 text-emerald-600" />}
      </button>
      <ProcessingConsentDialog
        open={asking}
        spaceName={space.data?.name ?? ""}
        serverName={connection.name}
        pending={use.isPending}
        onAllow={() => use.mutate(true)}
        onClose={() => setAsking(false)}
      />
    </>
  );
}

export function ProcessingConsentDialog({
  open,
  spaceName,
  serverName,
  pending,
  onAllow,
  onClose,
}: {
  open: boolean;
  spaceName: string;
  serverName: string;
  pending: boolean;
  onAllow: () => void;
  onClose: () => void;
}) {
  const { t } = useLingui();
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            <Trans>
              Process “{spaceName}” on {serverName}?
            </Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              This space is end-to-end encrypted. To transcribe and summarize on
              the server, the app sends the readable audio and text of each
              task.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <Ticks
          items={[
            t`The readable content is deleted as soon as the task ends.`,
            t`Your notes stay encrypted on the server.`,
            t`You can withdraw the permission in Encryption at any time.`,
          ]}
        />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            <Trans>Process on this computer</Trans>
          </Button>
          <Button disabled={pending} onClick={onAllow}>
            <Trans>Allow for this space</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
