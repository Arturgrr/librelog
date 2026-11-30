import { useLingui } from "@lingui/react/macro";

import { useLlmModelLists } from "./model-lists";
import { PROVIDERS } from "./shared";
import { useLlmProviderStatuses } from "./status";

import { useBuiltinProviderListed } from "~/settings/ai/shared/list-builtin";
import { providerDisplayName } from "~/settings/ai/shared/provider-labels";

/**
 * The models of every provider set up in Intelligence, by provider. `kept`
 * stays listed while its provider's list loads.
 */
export function useConfiguredLlmModels(kept?: {
  provider: string | undefined;
  model: string | undefined;
}) {
  const { i18n } = useLingui();
  const statuses = useLlmProviderStatuses();
  const lists = useLlmModelLists(statuses.providers);
  const builtinListed = useBuiltinProviderListed();

  return PROVIDERS.filter(
    ({ id }) =>
      statuses.providers[id]?.configured && (builtinListed || id !== "builtin"),
  ).flatMap((entry) => {
    const models = lists[entry.id]?.result?.models ?? [];
    const shown =
      entry.id === kept?.provider && kept.model && !models.includes(kept.model)
        ? [kept.model, ...models]
        : models;
    return shown.length > 0
      ? [{ provider: entry, label: providerDisplayName(entry, i18n), shown }]
      : [];
  });
}
