import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";

import { commands as localSttCommands } from "@anlg/plugin-local-stt";
import { Button } from "@anlg/ui/components/ui/button";

import { providerFetch } from "~/ai/provider-fetch";
import { setAiProvider } from "~/settings/providers";

/** The Whisper models among a Foundry Local `/models` listing. */
export function foundryWhisperModels(listing: unknown): string[] {
  const data =
    listing && typeof listing === "object" && "data" in listing
      ? (listing as { data: unknown }).data
      : null;
  if (!Array.isArray(data)) return [];
  return data
    .map((entry) =>
      entry && typeof entry === "object" && "id" in entry
        ? String((entry as { id: unknown }).id)
        : "",
    )
    .filter((id) => /whisper/i.test(id));
}

/**
 * On Windows, points the OpenAI-compatible provider at Microsoft Foundry
 * Local, which picks its own port, and offers the Whisper models it serves.
 */
export function FoundryLocalSetup({
  onSelect,
}: {
  onSelect: (model: string) => void;
}) {
  const detect = useMutation({
    mutationFn: async () => {
      const result = await localSttCommands.foundryLocalEndpoint();
      if (result.status === "error") throw new Error(result.error);
      const endpoint = result.data;
      if (!endpoint) return null;
      await setAiProvider("stt", "openai_compatible", { base_url: endpoint });
      const response = await providerFetch(`${endpoint}/models`);
      const models = response.ok
        ? foundryWhisperModels(await response.json())
        : [];
      return { endpoint, models };
    },
  });

  if (platform() !== "windows") return null;

  return (
    <div className="flex flex-col gap-2">
      <p className="text-muted-foreground text-xs">
        <Trans>
          Running Microsoft Foundry Local? Librelog can find its address and the
          Whisper models it has loaded.
        </Trans>
      </p>
      <div>
        <Button
          size="sm"
          variant="outline"
          disabled={detect.isPending}
          onClick={() => detect.mutate()}
        >
          <Trans>Use Foundry Local</Trans>
        </Button>
      </div>
      {detect.isError ? (
        <p className="text-destructive text-xs">{String(detect.error)}</p>
      ) : detect.isSuccess && !detect.data ? (
        <p className="text-muted-foreground text-xs">
          <Trans>
            Foundry Local isn't running. Start it with{" "}
            <code>foundry service start</code>, load a Whisper model, and try
            again.
          </Trans>
        </p>
      ) : detect.data ? (
        detect.data.models.length === 0 ? (
          <p className="text-muted-foreground text-xs">
            <Trans>
              Connected to {detect.data.endpoint}, but it serves no Whisper
              model yet. Load one, for example with{" "}
              <code>foundry model run whisper-tiny</code>.
            </Trans>
          </p>
        ) : (
          <div className="flex flex-wrap gap-2">
            {detect.data.models.map((model) => (
              <Button
                key={model}
                size="sm"
                variant="secondary"
                onClick={() => onSelect(model)}
              >
                {model}
              </Button>
            ))}
          </div>
        )
      ) : null}
    </div>
  );
}
