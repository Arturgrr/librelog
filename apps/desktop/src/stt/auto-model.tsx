import { useQueries, useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { useStore } from "zustand";

import { useActiveDictationPreset } from "~/dictation/presets";
import { useDictationStatus } from "~/dictation/state";
import {
  pickModelForLanguages,
  transcribesOnCpu,
} from "~/settings/ai/stt/on-device-recommendation";
import { sttDevicesQuery } from "~/settings/ai/stt/speech-engine";
import { useSetSettingValues } from "~/settings/queries";
import { useConfigValue, useConfigValues } from "~/shared/config";
import { listenerStore } from "~/store/zustand/listener/instance";
import { getTranscriptionLanguages } from "~/stt/capabilities";
import { STT_SELECTION_KEYS, sttSelection } from "~/stt/features";
import { localSttQueries } from "~/stt/useLocalSttModel";

type LocalModelEntry = {
  id: string;
  languages: readonly string[];
  isDownloaded: boolean;
};

/**
 * The selection that puts the best downloaded model for each one's languages
 * in place, or null when it already is. Only models on this computer take
 * part: a cloud model stays, and so does a dictation preset's.
 */
export function autoSttSelection({
  values,
  models,
  languages,
  dictationLanguage,
  dictationPreset,
  cpu,
}: {
  values: Parameters<typeof sttSelection>[1];
  models: readonly LocalModelEntry[];
  languages: readonly string[];
  /** The one language dictation is set to; empty follows `languages`. */
  dictationLanguage: string;
  dictationPreset: boolean;
  cpu: boolean;
}) {
  const downloaded = models.filter((model) => model.isDownloaded);
  const best = (current: string | undefined, spoken: readonly string[]) =>
    pickModelForLanguages(downloaded, spoken, { cpu, current });

  const updates: Record<string, string> = {};
  let notesModel = values.current_stt_model;
  if (values.current_stt_provider === "gguf") {
    const model = best(notesModel, languages);
    if (model && model !== notesModel) {
      updates.current_stt_model = model;
      notesModel = model;
    }
  }

  const dictation = sttSelection("dictation", values);
  if (dictation.provider === "gguf" && !dictationPreset) {
    const model = best(
      dictation.model,
      dictationLanguage ? [dictationLanguage] : languages,
    );
    const follows =
      values.current_stt_provider === "gguf" && model === notesModel;
    if (model && follows && dictation.own) {
      updates.dictation_stt_provider = "";
      updates.dictation_stt_model = "";
    } else if (
      model &&
      !follows &&
      (!dictation.own || model !== dictation.model)
    ) {
      updates.dictation_stt_provider = "gguf";
      updates.dictation_stt_model = model;
    }
  }
  return Object.keys(updates).length > 0 ? updates : null;
}

/** The languages spoken, with the models offered for this computer. */
export function useLocalModelsForLanguages(enabled = true) {
  const { ai_language, spoken_languages, local_stt_device } = useConfigValues([
    "ai_language",
    "spoken_languages",
    "local_stt_device",
  ] as const);
  const devices = useQuery({ ...sttDevicesQuery, enabled });
  const supported = useQuery({ ...localSttQueries.supportedModels(), enabled });
  const offered = (supported.data ?? []).filter(
    (model) => model.model_type === "gguf",
  );
  const downloads = useQueries({
    queries: offered.map((model) => ({
      ...localSttQueries.isDownloaded(model.key),
      enabled,
    })),
  });
  return {
    languages: getTranscriptionLanguages(ai_language, spoken_languages),
    cpu: transcribesOnCpu(devices.data, local_stt_device),
    models: offered.map((model, index) => ({
      id: model.key,
      languages: model.languages,
      displayName: model.display_name,
      sizeBytes: model.size_bytes,
      isDownloaded: downloads[index]?.data === true,
    })),
    isReady:
      devices.isFetched &&
      supported.isSuccess &&
      downloads.every((download) => download.isFetched),
  };
}

/**
 * Whether anything records, dictates or transcribes now, which uses the
 * selected model. A dictation's mode may use another, which the plugin refuses
 * to delete itself.
 */
export function useTranscribing() {
  const recording = useStore(
    listenerStore,
    (state) =>
      state.live.status !== "inactive" ||
      Object.keys(state.live.finalizingBySession).length > 0 ||
      Object.values(state.batch).some(
        (entry) => !entry.isComplete && !entry.terminalReason,
      ),
  );
  const dictating = useDictationStatus(
    (state) => state.capturing || state.pending > 0,
  );
  return recording || dictating;
}

export function AutoSttModelLifecycle() {
  return useConfigValue("stt_auto_model_per_language") ? (
    <AutoSttModel />
  ) : null;
}

/**
 * Changes the selected model ahead of time, when a language, a download or
 * the setting changes, so a recording or dictation starts as it always does.
 */
function AutoSttModel() {
  const values = useConfigValues(STT_SELECTION_KEYS);
  const dictationLanguage = useConfigValue("dictation_language");
  const dictationPreset = useActiveDictationPreset() !== null;
  const { languages, cpu, models, isReady } = useLocalModelsForLanguages();
  const transcribing = useTranscribing();
  const setValues = useSetSettingValues();
  const updates =
    isReady && !transcribing
      ? autoSttSelection({
          values,
          models,
          languages,
          dictationLanguage,
          dictationPreset,
          cpu,
        })
      : null;
  const pending = updates && JSON.stringify(updates);

  useEffect(() => {
    if (pending) setValues(JSON.parse(pending));
  }, [pending, setValues]);

  return null;
}
