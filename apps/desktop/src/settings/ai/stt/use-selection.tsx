import { useRef } from "react";

import type { useSttCatalog } from "./catalog";
import { getDefaultSttSelection } from "./selection";
import { type ProviderId, PROVIDERS } from "./shared";

import { PersistAiSelection } from "~/settings/ai/shared/persist-selection";
import {
  getConfiguredProviderIds,
  getVisibleModelSelection,
} from "~/settings/ai/shared/selection";
import { useSetSettingValues } from "~/settings/queries";
import { usePendingSttSelection } from "~/store/zustand/pending-stt-selection";
import { isConfiguredSttModel } from "~/stt/capabilities";
import {
  STT_FEATURE_KEYS,
  type SttFeature,
  useSttFeatureSelection,
} from "~/stt/features";
import { getDefaultSttModel } from "~/stt/model-selection";

export function useSttSelection(
  catalog: ReturnType<typeof useSttCatalog>,
  feature: SttFeature = "notes",
) {
  const { provider: current_stt_provider, model: current_stt_model } =
    useSttFeatureSelection(feature);
  const pending = usePendingSttSelection((state) => state.selection);
  const pendingSelection =
    (pending?.feature ?? "notes") === feature ? pending : null;
  const setSelection = useSetSettingValues();

  const selectedSttModel = isConfiguredSttModel(
    current_stt_provider,
    current_stt_model,
  )
    ? current_stt_model
    : undefined;
  const selectedProvider = current_stt_provider as ProviderId | undefined;
  const lastUsedModelsRef = useRef<Record<string, string>>(
    selectedProvider && selectedSttModel
      ? { [selectedProvider]: selectedSttModel }
      : {},
  );
  const visibleSelection = getVisibleModelSelection(
    selectedProvider,
    selectedSttModel,
    selectedProvider
      ? (catalog.providers[selectedProvider]?.configured ?? false)
      : false,
  );
  const defaultSelection =
    feature === "notes" && catalog.isReady && !visibleSelection.model
      ? getDefaultSttSelection(
          getConfiguredProviderIds(
            PROVIDERS.filter(({ disabled }) => !disabled),
            catalog.providers,
            selectedProvider,
          ),
          catalog.providers,
          selectedProvider,
          current_stt_model ||
            (selectedProvider
              ? lastUsedModelsRef.current[selectedProvider]
              : undefined),
        )
      : null;
  const current = defaultSelection ?? visibleSelection;

  const select = (provider: string, model: string) => {
    lastUsedModelsRef.current[provider] = model;
    usePendingSttSelection.setState({ selection: null });
    setSelection({
      [STT_FEATURE_KEYS[feature].provider]: provider,
      [STT_FEATURE_KEYS[feature].model]: model,
      // Otherwise the automatic choice would take this one's place right away.
      ...(provider === "gguf" ? { stt_auto_model_per_language: false } : {}),
    });
  };

  const lastUsedModel = (provider: string) =>
    (current.provider === provider ? current.model : undefined) ||
    lastUsedModelsRef.current[provider] ||
    getDefaultSttModel(provider) ||
    "";

  return {
    current: current.provider && current.model ? current : null,
    pendingSelection,
    select,
    lastUsedModel,
    persistDefault:
      defaultSelection && !pendingSelection ? (
        <PersistAiSelection
          key={`stt:${defaultSelection.provider}:${defaultSelection.model}`}
          type="stt"
          provider={defaultSelection.provider}
          model={defaultSelection.model}
        />
      ) : null,
  };
}
