import type { SettingKey } from "~/settings/schema";
import { useConfigValues } from "~/shared/config";

/** What transcribes with a model of its own; notes include recordings and files. */
export type SttFeature = "notes" | "dictation" | "annotate";

/** The settings that hold each one's model; empty follows the notes' model. */
export const STT_FEATURE_KEYS = {
  notes: { provider: "current_stt_provider", model: "current_stt_model" },
  dictation: {
    provider: "dictation_stt_provider",
    model: "dictation_stt_model",
  },
  annotate: { provider: "annotate_stt_provider", model: "annotate_stt_model" },
} as const satisfies Record<
  SttFeature,
  { provider: SettingKey; model: SettingKey }
>;

export const STT_SELECTION_KEYS = [
  "current_stt_provider",
  "current_stt_model",
  "dictation_stt_provider",
  "dictation_stt_model",
  "annotate_stt_provider",
  "annotate_stt_model",
] as const satisfies readonly SettingKey[];

type SelectionValues = Partial<
  Record<(typeof STT_SELECTION_KEYS)[number], string | undefined>
>;

/** The model `feature` transcribes with, and whether it is one of its own. */
export function sttSelection(feature: SttFeature, values: SelectionValues) {
  const keys = STT_FEATURE_KEYS[feature];
  const provider = values[keys.provider];
  const model = values[keys.model];
  if (feature === "notes") return { provider, model, own: true };
  return provider && model
    ? { provider, model, own: true }
    : {
        provider: values.current_stt_provider,
        model: values.current_stt_model,
        own: false,
      };
}

export function useSttFeatureSelection(feature: SttFeature) {
  return sttSelection(feature, useConfigValues(STT_SELECTION_KEYS));
}
