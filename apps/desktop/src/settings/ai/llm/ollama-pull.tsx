import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";

import { PROVIDERS } from "./shared";

import { providerRowId } from "~/settings/ai/shared";
import {
  type OllamaPullProgress,
  pullOllamaModel,
} from "~/settings/ai/shared/list-ollama";
import { DetailSection } from "~/settings/ai/shared/provider-detail";
import { DownloadProgressBar } from "~/settings/ai/stt/model-rows";
import { formatDownloadProgress } from "~/settings/ai/stt/shared";
import { useAiProvidersState } from "~/settings/providers";

// Models Ollama lists with tool use, which notes and chat need, from small to
// large.
const SUGGESTED_MODELS = [
  "qwen3:4b",
  "llama3.2:3b",
  "qwen3:8b",
  "llama3.1:8b",
  "gpt-oss:20b",
];

/** Downloads a model into Ollama with a progress bar, without a terminal. */
export function OllamaPull() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { providers } = useAiProvidersState("llm");
  const baseUrl =
    providers[providerRowId("llm", "ollama")]?.base_url?.trim() ||
    PROVIDERS.find(({ id }) => id === "ollama")?.baseUrl ||
    "";
  const [progress, setProgress] = useState<OllamaPullProgress | null>(null);
  const abort = useRef<AbortController | null>(null);

  const pull = useMutation({
    mutationFn: async (model: string) => {
      abort.current = new AbortController();
      setProgress(null);
      await pullOllamaModel(baseUrl, model, setProgress, abort.current.signal);
    },
    onSettled: () => {
      abort.current = null;
      void queryClient.invalidateQueries({ queryKey: ["models", "ollama"] });
    },
  });
  const form = useForm({
    defaultValues: { model: "" },
    onSubmit: ({ value }) => {
      const model = value.model.trim();
      if (model) pull.mutate(model);
    },
  });
  const cancelled = pull.error?.name === "AbortError";
  const percent = (progress?.fraction ?? 0) * 100;
  const progressLabel = formatDownloadProgress(percent);

  return (
    <DetailSection title={<Trans>Download a model</Trans>}>
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void form.handleSubmit();
        }}
      >
        <form.Field name="model">
          {(field) => (
            <Input
              aria-label={t`Ollama model name`}
              placeholder={t`Model name, like qwen3:4b`}
              className="h-8 min-w-0 flex-1"
              value={field.state.value}
              disabled={pull.isPending}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
        {pull.isPending ? (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => abort.current?.abort()}
          >
            <Trans>Cancel download</Trans>
          </Button>
        ) : (
          <Button type="submit" variant="outline" size="sm">
            <Trans>Download</Trans>
          </Button>
        )}
      </form>
      {pull.isPending ? (
        <div className="flex flex-col gap-1">
          <DownloadProgressBar
            label={t`Downloading ${pull.variables ?? ""}`}
            progress={percent}
          />
          <span className="text-faint font-mono text-xs">
            {progressLabel ? (
              <Trans>Downloading · {progressLabel}</Trans>
            ) : (
              (progress?.status ?? <Trans>Starting download…</Trans>)
            )}
          </span>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="text-muted-foreground text-xs">
            <Trans>Suggested:</Trans>
          </span>
          {SUGGESTED_MODELS.map((model) => (
            <Button
              key={model}
              type="button"
              variant="ghost"
              size="sm"
              className="h-6 px-2 font-mono text-xs"
              onClick={() => {
                form.setFieldValue("model", model);
                pull.mutate(model);
              }}
            >
              {model}
            </Button>
          ))}
        </div>
      )}
      {pull.isSuccess ? (
        <p role="status" className="text-muted-foreground text-xs">
          <Trans>{pull.variables} is ready. Choose it below.</Trans>
        </p>
      ) : null}
      {pull.error && !cancelled ? (
        <p role="alert" className="text-danger text-xs">
          {pull.error.message}
        </p>
      ) : null}
    </DetailSection>
  );
}
