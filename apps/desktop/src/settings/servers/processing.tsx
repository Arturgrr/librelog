import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useState } from "react";

import type { Connection, ServerSettings } from "@anlg/plugin-server";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";

import { useServerGet, useServerMutation } from "./api";
import { Segmented, ServerSection } from "./ui";

import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";

type Place = "server" | "gpu" | "runpod";

export function placeOf(settings: ServerSettings): Place {
  if (settings.executor === "run_pod") return "runpod";
  return settings.gpuSttUrl || settings.gpuLlmUrl ? "gpu" : "server";
}

/** Where this server transcribes, summarizes and indexes. */
export function Processing({ connection }: { connection: Connection }) {
  const settings = useServerGet<ServerSettings>(connection.id, "/v1/settings");
  if (!settings.data) return null;
  return (
    <ProcessingForm
      key={placeOf(settings.data)}
      connection={connection}
      settings={settings.data}
    />
  );
}

function ProcessingForm({
  connection,
  settings,
}: {
  connection: Connection;
  settings: ServerSettings;
}) {
  const { t } = useLingui();
  const [place, setPlace] = useState<Place>(placeOf(settings));
  const update = useServerMutation<Record<string, unknown>>(
    connection.id,
    (body) => ({ method: "PATCH", path: "/v1/settings", body }),
    { success: t`Saved` },
  );
  const form = useForm({
    defaultValues: {
      gpuSttUrl: settings.gpuSttUrl ?? "",
      gpuLlmUrl: settings.gpuLlmUrl ?? "",
      runpodApiKey: "",
      runpodSttEndpoint: settings.runpodSttEndpoint ?? "",
      runpodLlmEndpoint: settings.runpodLlmEndpoint ?? "",
      runpodEmbeddingEndpoint: settings.runpodEmbeddingEndpoint ?? "",
    },
    onSubmit: ({ value }) => {
      const text = (field: string) => field.trim() || null;
      if (place === "server")
        update.mutate({ executor: "local", gpuSttUrl: null, gpuLlmUrl: null });
      else if (place === "gpu")
        update.mutate({
          executor: "local",
          gpuSttUrl: text(value.gpuSttUrl),
          gpuLlmUrl: text(value.gpuLlmUrl),
        });
      else
        update.mutate({
          executor: "run_pod",
          // An empty key keeps the one the server already has.
          ...(value.runpodApiKey.trim()
            ? { runpodApiKey: value.runpodApiKey.trim() }
            : {}),
          runpodSttEndpoint: text(value.runpodSttEndpoint),
          runpodLlmEndpoint: text(value.runpodLlmEndpoint),
          runpodEmbeddingEndpoint: text(value.runpodEmbeddingEndpoint),
        });
    },
  });
  const field = (
    name: keyof typeof form.state.values,
    title: React.ReactNode,
    placeholder: string,
    secret = false,
  ) => (
    <SettingRow title={title}>
      {(labelProps) => (
        <form.Field name={name}>
          {(input) => (
            <Input
              {...labelProps}
              type={secret ? "password" : "text"}
              autoComplete="off"
              spellCheck={false}
              className={SETTING_CONTROL_CLASS}
              placeholder={placeholder}
              value={input.state.value}
              onChange={(event) => input.handleChange(event.target.value)}
            />
          )}
        </form.Field>
      )}
    </SettingRow>
  );

  return (
    <form
      className="flex flex-col gap-6"
      onSubmit={(event) => {
        event.preventDefault();
        void form.handleSubmit();
      }}
    >
      <ServerSection
        title={<Trans>Where to process</Trans>}
        description={
          <Trans>
            Transcription, summaries and search by meaning. The server itself
            needs no GPU.
          </Trans>
        }
      >
        <Segmented
          value={place}
          onChange={setPlace}
          options={[
            { value: "server", label: t`This server` },
            { value: "gpu", label: t`My GPU machine` },
            { value: "runpod", label: "RunPod" },
          ]}
        />
        {place === "server" && (
          <p className="text-muted-foreground text-xs">
            <Trans>
              Uses the speaches and Ollama installed next to the server. Without
              a GPU, expect about the length of the recording to transcribe it.
            </Trans>
          </p>
        )}
        {place === "gpu" && (
          <>
            <p className="text-muted-foreground text-xs">
              <Trans>
                Run speaches and Ollama on the machine with the GPU and enter
                their addresses. Tailscale is an easy way to reach it.
              </Trans>
            </p>
            {field(
              "gpuSttUrl",
              <Trans>Transcription (speaches)</Trans>,
              "http://gpu-box:8000",
            )}
            {field(
              "gpuLlmUrl",
              <Trans>Summaries (Ollama)</Trans>,
              "http://gpu-box:11434",
            )}
          </>
        )}
        {place === "runpod" && (
          <>
            <p className="text-muted-foreground text-xs">
              <Trans>
                Serverless GPUs on your own RunPod account, paid by the second
                of work. The key stays on the server and is never shown again.
              </Trans>
            </p>
            {field(
              "runpodApiKey",
              <Trans>API key</Trans>,
              settings.runpodConfigured ? "••••••••" : "rpa_…",
              true,
            )}
            {field(
              "runpodSttEndpoint",
              <Trans>Transcription endpoint</Trans>,
              t`Endpoint id`,
            )}
            {field(
              "runpodLlmEndpoint",
              <Trans>Summaries endpoint</Trans>,
              t`Endpoint id`,
            )}
            {field(
              "runpodEmbeddingEndpoint",
              <Trans>Search by meaning endpoint</Trans>,
              t`Optional`,
            )}
          </>
        )}
      </ServerSection>
      <Button type="submit" className="self-start" disabled={update.isPending}>
        <Trans>Save</Trans>
      </Button>
    </form>
  );
}
