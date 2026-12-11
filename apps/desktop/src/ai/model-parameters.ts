import type { SettingValues } from "~/settings/schema";

/**
 * Sampling and size limits the user set for one model. Each is unset unless
 * chosen, so the provider's own default applies.
 */
export type ModelParameters = {
  temperature?: number;
  topP?: number;
  maxTokens?: number;
  contextWindow?: number;
};

export type ModelParameterKey = keyof ModelParameters;

export const MODEL_PARAMETER_LIMITS: Record<
  ModelParameterKey,
  { min: number; max: number; integer: boolean }
> = {
  temperature: { min: 0, max: 2, integer: false },
  topP: { min: 0, max: 1, integer: false },
  maxTokens: { min: 1, max: 1_000_000, integer: true },
  contextWindow: { min: 1_024, max: 10_000_000, integer: true },
};

export function modelParametersKey(provider: string, model: string): string {
  return `${provider}:${model}`;
}

export function parseModelParameterValue(
  key: ModelParameterKey,
  value: unknown,
): number | undefined {
  const parsed =
    typeof value === "string" && value.trim() !== ""
      ? Number(value.trim())
      : value;
  if (typeof parsed !== "number" || !Number.isFinite(parsed)) {
    return undefined;
  }
  const { min, max, integer } = MODEL_PARAMETER_LIMITS[key];
  if (parsed < min || parsed > max || (integer && !Number.isInteger(parsed))) {
    return undefined;
  }
  return parsed;
}

export function parseModelParametersMap(
  value: unknown,
): Record<string, ModelParameters> {
  let parsed: unknown = value;
  if (typeof value === "string") {
    try {
      parsed = JSON.parse(value);
    } catch {
      return {};
    }
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return {};
  }

  const result: Record<string, ModelParameters> = {};
  for (const [model, entry] of Object.entries(parsed)) {
    if (!entry || typeof entry !== "object") continue;
    const parameters: ModelParameters = {};
    for (const key of Object.keys(
      MODEL_PARAMETER_LIMITS,
    ) as ModelParameterKey[]) {
      const number = parseModelParameterValue(
        key,
        (entry as Record<string, unknown>)[key],
      );
      if (number !== undefined) parameters[key] = number;
    }
    if (Object.keys(parameters).length > 0) result[model] = parameters;
  }
  return result;
}

export function getModelParameters(
  settingsValues: SettingValues,
  choice: { provider: string; model: string } | null,
): ModelParameters {
  if (!choice) return {};
  return (
    parseModelParametersMap(settingsValues.llm_model_parameters)[
      modelParametersKey(choice.provider, choice.model)
    ] ?? {}
  );
}

/** The settings value with one model's parameters replaced; empty ones are dropped. */
export function withModelParameters(
  current: unknown,
  choice: { provider: string; model: string },
  parameters: ModelParameters,
): string {
  const map = parseModelParametersMap(current);
  const key = modelParametersKey(choice.provider, choice.model);
  const kept = parseModelParametersMap({ [key]: parameters })[key];
  if (kept) map[key] = kept;
  else delete map[key];
  return JSON.stringify(map);
}
