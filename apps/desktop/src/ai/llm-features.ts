import type { SettingKey } from "~/settings/schema";

/** What can write with an AI model of its own. */
export type LlmFeature =
  | "notes"
  | "assistant"
  | "cleanup"
  | "screens"
  | "recap";

export const LLM_FEATURE_KEYS = {
  notes: { provider: "current_llm_provider", model: "current_llm_model" },
  assistant: {
    provider: "assistant_llm_provider",
    model: "assistant_llm_model",
  },
  cleanup: {
    provider: "dictation_cleanup_provider",
    model: "dictation_cleanup_model",
  },
  screens: {
    provider: "meeting_screen_descriptions_provider",
    model: "meeting_screen_descriptions_model",
  },
  recap: {
    provider: "screen_memory_recap_provider",
    model: "screen_memory_recap_model",
  },
} as const satisfies Record<
  LlmFeature,
  { provider: SettingKey; model: SettingKey }
>;

export const LLM_SELECTION_KEYS = [
  "current_llm_provider",
  "current_llm_model",
  "assistant_llm_provider",
  "assistant_llm_model",
  "dictation_cleanup_provider",
  "dictation_cleanup_model",
  "meeting_screen_descriptions_provider",
  "meeting_screen_descriptions_model",
  "screen_memory_recap_provider",
  "screen_memory_recap_model",
] as const satisfies readonly SettingKey[];

type SelectionValues = Partial<
  Record<(typeof LLM_SELECTION_KEYS)[number], string | undefined>
>;

/**
 * The model `feature` writes with. The assistant and cleanup follow the
 * notes' model until they get their own; the two that read the screen never
 * do, so what is on it goes only where the person chose.
 */
export function llmSelection(feature: LlmFeature, values: SelectionValues) {
  const keys = LLM_FEATURE_KEYS[feature];
  const provider = values[keys.provider] || undefined;
  const model = values[keys.model] || undefined;
  if (provider && model) return { provider, model, own: true };
  if (feature === "notes") return { provider, model, own: true };
  if (feature === "screens" || feature === "recap")
    return { provider: undefined, model: undefined, own: true };
  return {
    provider: values.current_llm_provider || undefined,
    model: values.current_llm_model || undefined,
    own: false,
  };
}
