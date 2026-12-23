import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";

import { commands as localSttCommands } from "@anlg/plugin-local-stt";
import type { AIProviderStorage } from "@anlg/store";

import { type ProviderId, PROVIDERS } from "~/settings/ai/stt/shared";
import { useAiProvidersState } from "~/settings/providers";
import { useSettingsReady } from "~/settings/queries";
import { useConfigValues } from "~/shared/config";
import { useBlockedServer, useNoteModels } from "~/spaces/models";
import {
  isLocalFileSttModel,
  isOnDeviceSttModel,
  isRealtimeLocalModel,
} from "~/stt/capabilities";
import { localSttQueries } from "~/stt/useLocalSttModel";

// Self-hosted servers often take no key.
const KEYLESS_PROVIDERS = new Set(["nvidia", "openai_compatible"]);
const ROUTED_PROVIDERS = new Set([
  "inworld",
  "gradium",
  "modulate",
  "alebex",
  "nvidia",
  "amazon_bedrock",
]);

/** How a cloud or self-hosted provider is reached with its saved settings; `null` until set up. */
export function cloudSttConnection(
  provider: string,
  model: string,
  config: AIProviderStorage | undefined,
) {
  const defaultBaseUrl = PROVIDERS.find(({ id }) => id === provider)?.baseUrl;
  const baseUrl = config?.base_url?.trim() || defaultBaseUrl?.trim();
  const apiKey = config?.api_key?.trim();
  if (!baseUrl || (!apiKey && !KEYLESS_PROVIDERS.has(provider))) {
    return null;
  }

  let routedBaseUrl = baseUrl;
  if (ROUTED_PROVIDERS.has(provider)) {
    const url = new URL(baseUrl);
    url.searchParams.set("provider", provider);
    routedBaseUrl = url.toString();
  }
  return { provider, model, baseUrl: routedBaseUrl, apiKey: apiKey ?? "" };
}

/**
 * How speech is transcribed: with the model chosen in Settings, or with the
 * company's for a note of its space. Without a note it is personal speech,
 * which never goes to a company's server.
 */
export const useSTTConnection = (sessionId?: string) => {
  const settingsReady = useSettingsReady();
  const { current_stt_provider, current_stt_model, local_stt_model_path } =
    useConfigValues([
      "current_stt_provider",
      "current_stt_model",
      "local_stt_model_path",
    ] as const) as {
      current_stt_provider: ProviderId | undefined;
      current_stt_model: string | undefined;
      local_stt_model_path: string | undefined;
    };

  const { providers, isReady: providerConfigReady } =
    useAiProvidersState("stt");
  const providerConfig = (
    current_stt_provider ? providers[`stt:${current_stt_provider}`] : undefined
  ) as AIProviderStorage | undefined;

  const localModel = isOnDeviceSttModel(current_stt_provider, current_stt_model)
    ? current_stt_model
    : null;
  const isLocalFile = isLocalFileSttModel(
    current_stt_provider,
    current_stt_model,
  );
  const isLocalModel = !!localModel || isLocalFile;

  const localBatchModel = useQuery({
    ...localSttQueries.isDownloaded("soniqo-parakeet-batch"),
    enabled: isRealtimeLocalModel(current_stt_model),
  });

  const local = useQuery({
    enabled: isLocalModel,
    queryKey: [
      "stt-connection",
      current_stt_provider,
      localModel,
      isLocalFile,
      local_stt_model_path,
    ],
    refetchInterval: (query) =>
      query.state.data?.status === "loading" ? 1000 : false,
    queryFn: async () => {
      if (isLocalFile) {
        const path = local_stt_model_path?.trim();
        if (!path) {
          return {
            status: "not_selected" as const,
            connection: null,
          };
        }

        const started = await localSttCommands.startServerForPath(path);
        if (started.status === "error") {
          return {
            status: "error" as const,
            error: started.error,
            connection: null,
          };
        }

        return {
          status: "ready" as const,
          connection: {
            provider: "local_file" as const,
            model: "local-file" as const,
            baseUrl: started.data,
            apiKey: "",
          },
        };
      }

      if (!localModel) {
        return null;
      }

      const downloaded = await localSttCommands.isModelDownloaded(localModel);
      if (downloaded.status !== "ok" || !downloaded.data) {
        return { status: "not_downloaded" as const, connection: null };
      }

      const serverResult = await localSttCommands.getServerForModel(localModel);

      if (serverResult.status !== "ok") {
        return null;
      }

      const server = serverResult.data;

      if (server?.status === "ready" && server.url) {
        return {
          status: "ready" as const,
          connection: {
            provider: current_stt_provider!,
            model: localModel,
            baseUrl: server.url,
            apiKey: "",
          },
        };
      }

      return {
        status: server?.status ?? "loading",
        connection: null,
      };
    },
  });

  const noteModels = useNoteModels(sessionId, "transcription");
  const teamEndpoint =
    noteModels.status === "team" ? noteModels.endpoint : null;

  const ownConnection = useMemo(() => {
    if (!current_stt_provider || !current_stt_model) {
      return null;
    }

    if (isLocalModel) {
      return local.data?.connection ?? null;
    }

    return cloudSttConnection(
      current_stt_provider,
      current_stt_model,
      providerConfig,
    );
  }, [
    current_stt_provider,
    current_stt_model,
    localModel,
    isLocalModel,
    local.data,
    providerConfig,
  ]);
  const blocked = useBlockedServer(
    ownConnection?.baseUrl,
    noteModels.status === "own" ? noteModels.team : null,
  );
  // Only a server speaking OpenAI's API can be a company's.
  const waitsForServers =
    !blocked.checked && ownConnection?.provider === "openai_compatible";

  const teamConnection = useMemo(
    () =>
      teamEndpoint && {
        ...teamEndpoint,
        provider: "openai_compatible" as const,
      },
    [teamEndpoint],
  );
  const connection =
    noteModels.status === "loading"
      ? null
      : (teamConnection ??
        (blocked.server || waitsForServers ? null : ownConnection));

  return {
    conn: connection,
    isReady:
      settingsReady &&
      connection !== null &&
      (teamConnection !== null ||
        (isLocalModel ? !local.isPending : providerConfigReady)),
    local,
    localBatchDiarizationAvailable: localBatchModel.data === true,
    isLocalModel: isLocalModel && teamConnection === null,
    /** The company whose server transcribes this note. */
    team: noteModels.status === "team" ? noteModels.team : null,
    /** The company server chosen in Settings, which this note can't go to. */
    blockedBy: teamConnection ? null : blocked.server,
  };
};
