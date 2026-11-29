import { t } from "@lingui/core/macro";
import { Trans } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { commands as localApi } from "@anlg/plugin-local-api";
import { Copy } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { Textarea } from "@anlg/ui/components/ui/textarea";
import { toast } from "@anlg/ui/components/ui/toast";

import { copyText } from "./clipboard";

import { useSetSettingValue, useSetSettingValues } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { TRANSCRIPTION_API_STATUS_QUERY_KEY } from "~/stt/transcription-api/lifecycle";

const TOKEN_QUERY_KEY = ["transcription-api-token"] as const;

async function unwrap<T>(
  promise: Promise<
    { status: "ok"; data: T } | { status: "error"; error: string }
  >,
): Promise<T> {
  const result = await promise;
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

export function TranscriptionApiSection() {
  const enabled = useConfigValue("local_transcription_api_enabled");
  const setEnabled = useSetSettingValue("local_transcription_api_enabled");

  return (
    <section className="flex flex-col gap-4">
      <h2 className="font-sans text-lg font-semibold">{t`Local transcription API`}</h2>
      <SettingSwitchRow
        title={t`Transcribe for other apps`}
        description={t`Other apps on this computer can send audio to an OpenAI-compatible endpoint and get it back transcribed by your on-device model. Nothing leaves your computer, and dictation always goes first.`}
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && (
        <>
          <ServerStatus />
          <ApiToken />
          <ServerOptions />
        </>
      )}
    </section>
  );
}

function ServerStatus() {
  const status = useQuery({
    queryKey: TRANSCRIPTION_API_STATUS_QUERY_KEY,
    queryFn: () => unwrap(localApi.transcriptionApiStatus()),
  });
  const url = status.data?.url;

  if (status.data?.error) {
    return <p className="text-destructive text-xs">{status.data.error}</p>;
  }
  if (!url) {
    return (
      <p className="text-muted-foreground text-xs">
        <Trans>Starting…</Trans>
      </p>
    );
  }
  const endpoint = `${url}/v1/audio/transcriptions`;
  return (
    <div className="flex items-center justify-between gap-3">
      <div className="flex min-w-0 flex-col">
        <span className="text-sm font-medium">
          <Trans>Endpoint</Trans>
        </span>
        <code className="text-muted-foreground truncate text-xs">
          {endpoint}
        </code>
      </div>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="h-7 shrink-0"
        onClick={() => void copyText(endpoint, t`Endpoint copied`)}
      >
        <Copy className="size-3.5" />
        <Trans>Copy</Trans>
      </Button>
    </div>
  );
}

function ApiToken() {
  const queryClient = useQueryClient();
  const token = useQuery({
    queryKey: TOKEN_QUERY_KEY,
    queryFn: () => unwrap(localApi.transcriptionApiToken()),
  });
  const regenerate = useMutation({
    mutationFn: () => unwrap(localApi.regenerateTranscriptionApiToken()),
    onSuccess: (next) => {
      queryClient.setQueryData(TOKEN_QUERY_KEY, next);
      toast.success(
        t`New token in use. Apps with the old one need the new one.`,
      );
    },
    onError: (error) => toast.error(error.message),
  });

  return (
    <div className="flex flex-col gap-2">
      <div>
        <h3 className="mb-1 text-sm font-medium">
          <Trans>Token</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Apps send it as "Authorization: Bearer" with every request. It is
            kept in your system's secure storage.
          </Trans>
        </p>
      </div>
      {token.error ? (
        <p className="text-destructive text-xs">{token.error.message}</p>
      ) : (
        <div className="flex items-center gap-2">
          <code className="bg-muted scrollbar-hide min-w-0 flex-1 overflow-x-auto rounded-md px-1.5 py-0.5 text-xs">
            {token.data ?? "…"}
          </code>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="h-7 shrink-0"
            disabled={!token.data}
            onClick={() =>
              token.data && void copyText(token.data, t`Token copied`)
            }
          >
            <Copy className="size-3.5" />
            <Trans>Copy</Trans>
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="h-7 shrink-0"
            disabled={regenerate.isPending}
            onClick={() => regenerate.mutate()}
          >
            <Trans>Regenerate</Trans>
          </Button>
        </div>
      )}
    </div>
  );
}

function ServerOptions() {
  const port = useConfigValue("local_transcription_api_port");
  const maxUploadMb = useConfigValue("local_transcription_api_max_upload_mb");
  const origins = useConfigValue("local_transcription_api_allowed_origins");
  const setValues = useSetSettingValues();
  const form = useForm({
    defaultValues: {
      port: String(port),
      maxUploadMb: String(maxUploadMb),
      origins: origins || "",
    },
    onSubmit: ({ value }) => {
      setValues({
        local_transcription_api_port: Number(value.port),
        local_transcription_api_max_upload_mb: Number(value.maxUploadMb),
        local_transcription_api_allowed_origins: value.origins.trim(),
      });
      toast.success(t`Local transcription API settings saved`);
    },
  });

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <div className="flex flex-wrap gap-4">
        <form.Field
          name="port"
          validators={{
            onChange: ({ value }) => {
              const number = Number(value);
              return Number.isInteger(number) &&
                number >= 1024 &&
                number <= 65535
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
              />
              {field.state.meta.errors[0] && (
                <span className="text-destructive text-xs font-normal">
                  {field.state.meta.errors[0]}
                </span>
              )}
            </label>
          )}
        </form.Field>
        <form.Field
          name="maxUploadMb"
          validators={{
            onChange: ({ value }) => {
              const number = Number(value);
              return Number.isInteger(number) && number >= 1 && number <= 1024
                ? undefined
                : t`Use 1 to 1024 MB.`;
            },
          }}
        >
          {(field) => (
            <label className="flex flex-col gap-1 text-sm font-medium">
              <Trans>Largest upload (MB)</Trans>
              <Input
                className="h-7 w-32"
                inputMode="numeric"
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
              />
              {field.state.meta.errors[0] && (
                <span className="text-destructive text-xs font-normal">
                  {field.state.meta.errors[0]}
                </span>
              )}
            </label>
          )}
        </form.Field>
      </div>
      <form.Field name="origins">
        {(field) => (
          <label className="flex flex-col gap-1 text-sm font-medium">
            <Trans>Web pages allowed to call the API</Trans>
            <span className="text-muted-foreground text-xs font-normal">
              <Trans>
                One origin per line, such as https://example.com. Leave it empty
                to refuse every request from a web page, which is the safest
                choice.
              </Trans>
            </span>
            <Textarea
              className="min-h-16 text-xs"
              value={field.state.value}
              placeholder="https://example.com"
              onChange={(event) => field.handleChange(event.target.value)}
            />
          </label>
        )}
      </form.Field>
      <form.Subscribe selector={(state) => state.canSubmit}>
        {(canSubmit) => (
          <div>
            <Button
              type="submit"
              size="sm"
              variant="outline"
              disabled={!canSubmit}
            >
              <Trans>Save</Trans>
            </Button>
          </div>
        )}
      </form.Subscribe>
    </form>
  );
}
