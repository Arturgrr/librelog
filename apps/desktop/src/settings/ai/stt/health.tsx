import { useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { fetch as tauriFetch } from "@tauri-apps/plugin-http";

import { usesDeferredProviderAuthentication } from "@anlg/provider-validation";

import { withNetworkProxy } from "~/shared/network-proxy";
import {
  isLocalFileSttModel,
  isLocalSttProvider,
  isOnDeviceSttModel,
} from "~/stt/capabilities";
import { type SttFeature, useSttFeatureSelection } from "~/stt/features";
import { useSTTConnection } from "~/stt/useSTTConnection";

type HealthStatus = {
  status: "pending" | "error" | "success" | null;
  message?: string;
};

function useDeepgramHealth(enabled: boolean, apiKey?: string) {
  return useQuery({
    enabled,
    queryKey: ["stt-health-check", "deepgram", apiKey],
    staleTime: 0,
    retry: 3,
    retryDelay: 200,
    queryFn: async () => {
      const url = "https://api.deepgram.com/v1/projects";
      const response = await tauriFetch(
        url,
        withNetworkProxy(url, {
          headers: {
            Authorization: `Token ${apiKey}`,
          },
        }),
      );
      if (!response.ok) {
        throw new Error(`${response.status} ${response.statusText}`);
      }
      return response.status;
    },
  });
}

export function useConnectionHealth(
  feature: SttFeature = "notes",
): HealthStatus {
  const { t } = useLingui();
  const { conn, local } = useSTTConnection(feature);
  const { provider: current_stt_provider, model: current_stt_model } =
    useSttFeatureSelection(feature);

  const isLocalModel =
    isOnDeviceSttModel(current_stt_provider, current_stt_model) ||
    isLocalFileSttModel(current_stt_provider, current_stt_model);
  const isManagedProvider = isLocalSttProvider(current_stt_provider);
  const isCloud = !isManagedProvider;
  const isDeepgram = current_stt_provider === "deepgram";

  const deepgramHealth = useDeepgramHealth(isDeepgram && !!conn, conn?.apiKey);

  if (isManagedProvider && current_stt_model && !isCloud && !isLocalModel) {
    return {
      status: "error",
      message: t`Selected model is no longer available.`,
    };
  }

  if (isLocalModel) {
    const serverStatus = local.data?.status ?? "unavailable";
    if (serverStatus === "not_downloaded") {
      return {
        status: "error",
        message: t`Selected model is not downloaded.`,
      };
    }
    if (serverStatus === "not_selected") {
      return {
        status: "error",
        message: t`Choose a local transcription model file.`,
      };
    }
    if (serverStatus === "error") {
      return {
        status: "error",
        message:
          local.data && "error" in local.data
            ? local.data.error
            : t`Could not load the local speech-to-text model.`,
      };
    }
    if (serverStatus === "loading") {
      return {
        status: "pending",
        message: t`Local STT server is starting up…`,
      };
    }
    if (serverStatus === "ready" && conn) {
      return { status: "success" };
    }
    return {
      status: "error",
      message: t`Could not connect to the local speech-to-text model.`,
    };
  }

  if (!conn) {
    return { status: "error", message: t`Provider not configured.` };
  }

  if (isDeepgram) {
    if (deepgramHealth.isPending) {
      return { status: "pending", message: t`Verifying API key...` };
    }
    if (deepgramHealth.isError) {
      return {
        status: "error",
        message: t`API key verification failed: ${deepgramHealth.error.message}`,
      };
    }
    if (deepgramHealth.isSuccess) {
      return { status: "success" };
    }
  }

  if (usesDeferredProviderAuthentication("stt", current_stt_provider ?? "")) {
    return {
      status: null,
      message: t`Credentials will be checked when transcription starts.`,
    };
  }
  return { status: "success" };
}
