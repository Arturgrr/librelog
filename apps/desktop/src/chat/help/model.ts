import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";

import type { LlmModelEntry } from "@anlg/plugin-local-llm";

import { isCleanupOnlyModel } from "~/ai/cleanup-only-model";
import { useAssistantLanguageModel, useLanguageModelFactory } from "~/ai/hooks";
import { BUILTIN_PROVIDER_ID } from "~/settings/ai/llm/builtin-downloads";
import { builtinQueries } from "~/settings/ai/shared/list-builtin";

type ChatModel = NonNullable<ReturnType<typeof useAssistantLanguageModel>>;

export type HelpModel =
  | { status: "ready"; model: ChatModel; builtin: boolean }
  | { status: "checking" }
  /** No chat model is set up; the built-in `offer` can be downloaded. */
  | { status: "download"; offer: LlmModelEntry }
  /** No chat model is set up and this computer can't run a built-in one. */
  | { status: "unavailable" };

/**
 * The built-in model help would download: a downloaded one that fits
 * first, then the one Settings recommends for this computer, then the one
 * onboarding offers.
 */
export function pickBuiltinHelpModel(models: LlmModelEntry[]) {
  const fitting = models.filter(
    (model) =>
      model.admission.fit !== "tooLarge" && !isCleanupOnlyModel(model.id),
  );
  return (
    fitting.find((model) => model.downloaded) ??
    fitting.find((model) => model.best) ??
    fitting.find((model) => model.default) ??
    fitting[0] ??
    null
  );
}

/**
 * The model the help chat answers with: the chat model the user set up, or
 * else a built-in model running on this computer, which may need a download.
 */
export function useHelpModel(): HelpModel {
  const configured = useAssistantLanguageModel();
  const factory = useLanguageModelFactory();
  const runtime = useQuery({
    ...builtinQueries.runtime(),
    enabled: !configured,
  });
  const models = useQuery({
    ...builtinQueries.models(),
    enabled: !configured && runtime.data?.available === true,
  });

  return useMemo((): HelpModel => {
    if (configured)
      return { status: "ready", model: configured, builtin: false };
    if (runtime.isPending) return { status: "checking" };
    if (!runtime.data?.available) return { status: "unavailable" };
    if (models.isPending) return { status: "checking" };
    const offer = pickBuiltinHelpModel(models.data ?? []);
    if (!offer) return { status: "unavailable" };
    if (!offer.downloaded) return { status: "download", offer };
    const model = factory({ provider: BUILTIN_PROVIDER_ID, model: offer.id });
    return model
      ? { status: "ready", model, builtin: true }
      : { status: "unavailable" };
  }, [
    configured,
    runtime.isPending,
    runtime.data,
    models.isPending,
    models.data,
    factory,
  ]);
}
