import { useQueries, useQuery } from "@tanstack/react-query";
import { arch, platform } from "@tauri-apps/plugin-os";

import {
  commands as localSttCommands,
  type SttModelType,
} from "@anlg/plugin-local-stt";
import type { AIProviderStorage } from "@anlg/store";

import { displayModelLabel, PROVIDERS } from "~/settings/ai/stt/shared";
import { useAiProvidersState } from "~/settings/providers";
import { syncLocalSttServer } from "~/settings/queries";
import { useConnections } from "~/settings/servers/api";
import { useConfigValues } from "~/shared/config";
import { blockedServer } from "~/spaces/models";
import { useNoteSpace } from "~/spaces/queries";
import {
  getTranscriptionLanguages,
  isLocalSttProvider,
  isLocalSttProviderAvailable,
  isOnDeviceSttModel,
  isSupportedLanguagesBatch,
} from "~/stt/capabilities";
import { getDefaultSttModel } from "~/stt/model-selection";
import { localSttQueries } from "~/stt/useLocalSttModel";
import { getBatchProvider } from "~/stt/useRunBatch";
import { cloudSttConnection, useSTTConnection } from "~/stt/useSTTConnection";

/** A model a recording can be transcribed with, and how to reach it. */
export type TranscriptionTarget = {
  provider: string;
  model: string;
  label: string;
  baseUrl: string;
  apiKey: string;
};

const LOCAL_PROVIDERS: Partial<Record<SttModelType, string>> = {
  soniqo: "soniqo",
  appleSpeech: "apple_speech",
  gguf: "gguf",
};

export const targetKey = (target: { provider: string; model: string }) =>
  `${target.provider}:${target.model}`;

/**
 * The models a kept recording can be transcribed with: the selected one,
 * the on-device models installed here, and the default model of each other
 * provider set up with a key, when they take the languages transcription
 * uses, or `language` when one is chosen for this run. A company's server is
 * only among them for that company's notes.
 */
export function useTranscriptionTargets(language?: string, sessionId?: string) {
  const { conn } = useSTTConnection(sessionId);
  const { data: servers = [] } = useConnections();
  const team = useNoteSpace(sessionId)?.team ?? null;
  const { providers } = useAiProvidersState("stt");
  const { ai_language, spoken_languages } = useConfigValues([
    "ai_language",
    "spoken_languages",
  ] as const);
  const languages = language
    ? [language]
    : getTranscriptionLanguages(ai_language, spoken_languages);
  const currentPlatform = platform();
  const currentArch = arch();
  const onDevice = Object.values(LOCAL_PROVIDERS).some((provider) =>
    isLocalSttProviderAvailable(provider, currentPlatform, currentArch),
  );
  const supported = useQuery({
    ...localSttQueries.supportedModels(),
    enabled: onDevice,
  });
  const localModels = onDevice
    ? (supported.data ?? []).flatMap((model) => {
        const provider = LOCAL_PROVIDERS[model.model_type];
        return provider
          ? [{ provider, model: model.key, label: model.display_name }]
          : [];
      })
    : [];
  const downloaded = useQueries({
    queries: localModels.map((model) => ({
      ...localSttQueries.isDownloaded(model.model),
      enabled: onDevice,
    })),
  });

  const candidates: TranscriptionTarget[] = [];
  if (conn && getBatchProvider(conn.provider, conn.model)) {
    candidates.push({
      provider: conn.provider,
      model: conn.model,
      label: displayModelLabel(conn.model),
      baseUrl: conn.baseUrl,
      apiKey: conn.apiKey,
    });
  }
  localModels.forEach((model, index) => {
    if (
      downloaded[index]?.data === true &&
      !candidates.some((candidate) => candidate.model === model.model)
    ) {
      candidates.push({ ...model, baseUrl: "", apiKey: "" });
    }
  });
  for (const { id, displayName } of PROVIDERS) {
    const model = getDefaultSttModel(id);
    if (
      !model ||
      isLocalSttProvider(id) ||
      candidates.some((candidate) => candidate.provider === id) ||
      !getBatchProvider(id, model)
    ) {
      continue;
    }
    const connection = cloudSttConnection(
      id,
      model,
      providers[`stt:${id}`] as AIProviderStorage | undefined,
    );
    if (connection && !blockedServer(connection.baseUrl, team, servers)) {
      candidates.push({
        ...connection,
        label: `${displayName} · ${displayModelLabel(model)}`,
      });
    }
  }

  const usable = useQuery({
    enabled: candidates.length > 0,
    queryKey: ["transcription-targets", candidates.map(targetKey), languages],
    queryFn: async () => {
      const checks = await Promise.all(
        candidates.map(async ({ provider, model }) => {
          const batch = getBatchProvider(provider, model);
          return batch &&
            (await isSupportedLanguagesBatch(batch, model, languages))
            ? targetKey({ provider, model })
            : null;
        }),
      );
      return checks.filter((key) => key !== null);
    },
  });

  return {
    models: candidates.filter((candidate) =>
      usable.data?.includes(targetKey(candidate)),
    ),
    isLoading:
      usable.isLoading ||
      supported.isLoading ||
      downloaded.some((query) => query.isLoading),
  };
}

/**
 * Where `target` is reached once its server runs: a downloaded model that is
 * not the selected one has no local server yet, and starting one replaces the
 * selected model's server. Returns the URL to use and how to put the selected
 * model's server back.
 */
export async function prepareTranscriptionTarget(
  target: Pick<TranscriptionTarget, "provider" | "model" | "baseUrl">,
): Promise<{ baseUrl: string; restore: () => Promise<void> }> {
  if (
    target.baseUrl ||
    !isOnDeviceSttModel(target.provider, target.model) ||
    getBatchProvider(target.provider, target.model) !== "whispercpp"
  ) {
    return { baseUrl: target.baseUrl, restore: async () => {} };
  }

  const started = await localSttCommands.startServer(target.model);
  if (started.status === "error") {
    throw new Error(started.error);
  }
  return { baseUrl: started.data, restore: syncLocalSttServer };
}

/** The model and language picked for one run; unset ones follow Settings. */
export type TranscriptionChoice = {
  target?: TranscriptionTarget;
  language?: string;
};

/**
 * Runs `run` with the batch options of `choice`. A picked on-device model's
 * server runs for this run only; the selected model's is put back after.
 */
export async function withTranscriptionChoice<T>(
  choice: TranscriptionChoice | undefined,
  run: (options: {
    languages?: string[];
    provider?: string;
    model?: string;
    baseUrl?: string;
    apiKey?: string;
  }) => Promise<T>,
): Promise<T> {
  const languages = choice?.language ? [choice.language] : undefined;
  if (!choice?.target) return run({ languages });
  const { target } = choice;
  const prepared = await prepareTranscriptionTarget(target);
  try {
    return await run({
      languages,
      provider: target.provider,
      model: target.model,
      baseUrl: prepared.baseUrl,
      apiKey: target.apiKey,
    });
  } finally {
    await prepared.restore().catch(console.error);
  }
}
