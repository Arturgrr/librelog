import { llmModelReadsImages, type LlmModelList } from "./model-lists";
import type { Provider } from "./shared";
import { isSubscriptionProviderId } from "./subscriptions";

import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import {
  matchesSearch,
  normalizeSearch,
  providerMatchesSearch,
} from "~/settings/ai/shared/provider-search";

export type LlmProviderGroup = "local" | "subscription" | "api" | "custom";

export type LlmFilters = {
  where: "all" | "local" | "subscription" | "api";
  readsImages: boolean;
};

export const NO_LLM_FILTERS: LlmFilters = { where: "all", readsImages: false };

const LOCAL_PROVIDERS: readonly string[] = [
  "builtin",
  "apple_foundation",
  "ollama",
  "lmstudio",
  "unsloth",
];

/** Whether the provider's models run on this computer. */
export function isLocalLlmProvider(providerId: string) {
  return LOCAL_PROVIDERS.includes(providerId);
}

// Local servers can be pointed elsewhere, and Ollama also serves models it
// runs in its cloud.
const LOCAL_SERVER_PROVIDERS: readonly string[] = [
  "ollama",
  "lmstudio",
  "unsloth",
];

/** Whether `conn` runs on this computer, so nothing it is sent leaves it. */
export function llmRunsOnThisComputer(conn: {
  providerId: string;
  modelId: string;
  baseUrl: string;
}) {
  if (!isLocalLlmProvider(conn.providerId)) return false;
  if (!LOCAL_SERVER_PROVIDERS.includes(conn.providerId)) return true;
  return isLoopbackUrl(conn.baseUrl) && !/[-:]cloud$/iu.test(conn.modelId);
}

function isLoopbackUrl(baseUrl: string) {
  let host: string;
  try {
    host = new URL(baseUrl).hostname.toLowerCase();
  } catch {
    return false;
  }
  return (
    host === "localhost" ||
    host.endsWith(".localhost") ||
    host === "[::1]" ||
    /^127\.\d+\.\d+\.\d+$/u.test(host)
  );
}

export function llmProviderGroup(provider: Provider): LlmProviderGroup {
  if (isLocalLlmProvider(provider.id)) return "local";
  if (
    provider.authKind === "subscription" ||
    isSubscriptionProviderId(provider.id)
  )
    return "subscription";
  if (provider.id === "custom") return "custom";
  return "api";
}

export function hasActiveLlmFilters(search: string, filters: LlmFilters) {
  return (
    !!normalizeSearch(search) || filters.where !== "all" || filters.readsImages
  );
}

export type LlmEntry = {
  provider: Provider;
  list?: LlmModelList;
  models: string[];
};

export function browseLlmEntries(
  providers: readonly Provider[],
  lists: Record<string, LlmModelList>,
  search: string,
  filters: LlmFilters,
): LlmEntry[] {
  const query = normalizeSearch(search);

  return providers.flatMap((provider) => {
    const group = llmProviderGroup(provider);
    if (
      filters.where !== "all" &&
      group !== filters.where &&
      !(filters.where === "api" && group === "custom")
    ) {
      return [];
    }

    const list = lists[provider.id];
    const allModels = list?.result?.models ?? [];
    const providerMatches = providerMatchesSearch(provider, query);
    const models = allModels.filter(
      (model) =>
        (providerMatches ||
          matchesSearch(query, model, displayLlmModelId(model))) &&
        (!filters.readsImages ||
          llmModelReadsImages(
            provider.id,
            model,
            list?.result?.metadata[model],
          )),
    );
    const visible =
      models.length > 0 || (providerMatches && !filters.readsImages);

    return visible ? [{ provider, list, models }] : [];
  });
}
