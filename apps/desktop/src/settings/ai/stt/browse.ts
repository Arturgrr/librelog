import {
  type SttMode,
  type SttModelEntry,
  type SttProviderGroup,
  type SttProviderStatus,
  sttModelMode,
  sttProviderGroup,
  usesFreeformSttModel,
} from "./catalog";
import type { LanguageSupport } from "./language-support";
import { displayModelLabel, PROVIDERS } from "./shared";

import {
  matchesSearch,
  normalizeSearch,
  providerMatchesSearch,
} from "~/settings/ai/shared/provider-search";

type SttProvider = (typeof PROVIDERS)[number];

export type SttFilters = {
  where: "all" | SttProviderGroup;
  mode: SttMode | null;
  transcribesMyLanguages: boolean;
  /** Only models already on this computer. */
  downloadedOnly: boolean;
  /** `recommended` keeps the catalog's order. */
  sort: "recommended" | "name" | "size";
};

export const NO_STT_FILTERS: SttFilters = {
  where: "all",
  mode: null,
  transcribesMyLanguages: false,
  downloadedOnly: false,
  sort: "recommended",
};

export type SttEntry = {
  provider: SttProvider;
  status: SttProviderStatus;
  models: SttModelEntry[];
};

// Self-hosted providers take a model id instead of a catalogue, so the id they
// would use stands in as their only model for filtering and language checks.
export function sttEntryModels(
  providerId: string,
  status: SttProviderStatus,
  freeformModel: string,
): SttModelEntry[] {
  if (!usesFreeformSttModel(providerId)) {
    return status.models;
  }

  return [
    {
      id: freeformModel,
      isDownloaded: true,
      isDeprecated: false,
      recommended: null,
      mode: sttModelMode(providerId, freeformModel),
    },
  ];
}

export function hasActiveSttFilters(search: string, filters: SttFilters) {
  return (
    !!normalizeSearch(search) ||
    filters.where !== "all" ||
    filters.mode !== null ||
    filters.transcribesMyLanguages ||
    filters.downloadedOnly
  );
}

// Unknown sizes go last; equal ones by name.
function compareModels(
  sort: SttFilters["sort"],
  a: SttModelEntry,
  b: SttModelEntry,
) {
  const byName = displayModelLabel(a.id, a.displayName).localeCompare(
    displayModelLabel(b.id, b.displayName),
    undefined,
    { numeric: true, sensitivity: "base" },
  );
  if (sort === "size") {
    const size = (a.sizeBytes ?? Infinity) - (b.sizeBytes ?? Infinity);
    if (size) return size;
  }
  return byName;
}

export function browseSttEntries(
  entries: readonly SttEntry[],
  search: string,
  filters: SttFilters,
  languageSupport: (
    provider: string,
    model: string,
  ) => LanguageSupport | undefined,
): SttEntry[] {
  const query = normalizeSearch(search);

  return entries.flatMap((entry) => {
    if (
      filters.where !== "all" &&
      sttProviderGroup(entry.provider.id) !== filters.where
    ) {
      return [];
    }

    const providerMatches = providerMatchesSearch(entry.provider, query);
    const isLocal = sttProviderGroup(entry.provider.id) === "local";
    const models = entry.models.filter(
      (model) =>
        (providerMatches ||
          matchesSearch(
            query,
            model.id,
            displayModelLabel(model.id, model.displayName),
          )) &&
        (!filters.mode || model.mode === filters.mode) &&
        (!filters.transcribesMyLanguages ||
          languageSupport(entry.provider.id, model.id)?.supported !== false) &&
        (!filters.downloadedOnly || (isLocal && model.isDownloaded)),
    );
    if (filters.sort !== "recommended") {
      models.sort((a, b) => compareModels(filters.sort, a, b));
    }
    const showsWithoutModels =
      providerMatches &&
      entry.models.length === 0 &&
      !filters.mode &&
      !filters.transcribesMyLanguages &&
      !filters.downloadedOnly;

    return models.length > 0 || showsWithoutModels
      ? [{ ...entry, models }]
      : [];
  });
}
