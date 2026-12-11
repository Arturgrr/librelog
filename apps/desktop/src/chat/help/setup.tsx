import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands as localLlmCommands,
  events as localLlmEvents,
} from "@anlg/plugin-local-llm";
import { Button } from "@anlg/ui/components/ui/button";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import type { HelpModel } from "./model";

import { asLlmError, builtinErrorMessage } from "~/ai/builtin-fetch";
import { formatSize } from "~/settings/general/storage/disk-usage";
import { useTabs } from "~/store/zustand/tabs";

/**
 * What the help chat shows while it has no model: a built-in model to
 * download, or why none can run here, with a way to set one up.
 */
export function HelpModelSetup({
  help,
}: {
  help: Exclude<HelpModel, { status: "ready" }>;
}) {
  const { i18n } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  const [progress, setProgress] = useState<number | null>(null);
  const offer = help.status === "download" ? help.offer : null;
  const download = useMutation({
    mutationFn: async () => {
      if (!offer) return;
      setProgress(0);
      const result = await localLlmCommands.downloadModel(offer.id);
      if (result.status === "error")
        throw new Error(builtinErrorMessage(asLlmError(result.error)));
    },
    onError: () => setProgress(null),
  });

  useMountEffect(() => {
    let stop: (() => void) | undefined;
    let disposed = false;
    void localLlmEvents.llmDownloadProgress
      .listen(({ payload }) => {
        if (payload.model !== offer?.id) return;
        const { status } = payload;
        if (typeof status === "object" && "downloading" in status)
          setProgress(status.downloading);
        else setProgress(null);
      })
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      });
    return () => {
      disposed = true;
      stop?.();
    };
  });

  const setUpModel = (
    <Button
      variant="outline"
      size="sm"
      onClick={() =>
        openNew({ type: "settings", state: { tab: "intelligence" } })
      }
    >
      <Trans>Set up an AI model</Trans>
    </Button>
  );

  return (
    <div className="flex flex-col gap-3 px-4 py-6 text-sm">
      <p className="font-medium">
        <Trans>Ask how to use Librelog</Trans>
      </p>
      {help.status === "checking" ? (
        <p className="text-muted-foreground">
          <Trans>Checking for a model…</Trans>
        </p>
      ) : offer ? (
        <>
          <p className="text-muted-foreground">
            <Trans>
              Help answers from Librelog's documentation and your settings. You
              haven't set up a chat model, so it can use {offer.displayName},
              which runs on this computer after a one-time download of{" "}
              {formatSize(offer.sizeBytes, i18n.locale)}.
            </Trans>
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              disabled={download.isPending || offer.downloading}
              onClick={() => download.mutate()}
            >
              {progress !== null ? (
                <Trans>Downloading… {Math.round(progress)}%</Trans>
              ) : (
                <Trans>Download and ask</Trans>
              )}
            </Button>
            {setUpModel}
          </div>
          {download.isError && (
            <p role="alert" className="text-destructive text-xs">
              {download.error.message}
            </p>
          )}
        </>
      ) : (
        <>
          <p className="text-muted-foreground">
            <Trans>
              Help needs a chat model. This computer can't run Librelog's
              built-in models, so set up a provider or a local model such as
              Ollama in Settings › Intelligence.
            </Trans>
          </p>
          <div>{setUpModel}</div>
        </>
      )}
    </div>
  );
}
