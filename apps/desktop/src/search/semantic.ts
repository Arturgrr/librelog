import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import {
  commands,
  events,
  type SemanticSearchInput,
  type SemanticSearchPage,
  type SemanticStatus,
} from "@anlg/plugin-semantic-search";

import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue, useConfigValue } from "~/shared/config";

export const SEMANTIC_STATUS_KEY = ["semantic-search", "status"] as const;

async function loadStatus(): Promise<SemanticStatus> {
  const result = await commands.status();
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * The model and index, kept current by the plugin's events; `downloadPercent`
 * is set while the model downloads.
 */
export function useSemanticSearchStatus() {
  const queryClient = useQueryClient();
  const [downloadPercent, setDownloadPercent] = useState<number | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const status = useQuery({
    queryKey: SEMANTIC_STATUS_KEY,
    queryFn: loadStatus,
  });

  useEffect(() => {
    const unlisteners = [
      events.semanticDownloadProgress.listen(({ payload: { status } }) => {
        if (status === "completed") {
          setDownloadPercent(null);
          void queryClient.invalidateQueries({ queryKey: SEMANTIC_STATUS_KEY });
        } else if ("downloading" in status) {
          setDownloadError(null);
          setDownloadPercent(status.downloading);
        } else {
          setDownloadPercent(null);
          setDownloadError(status.failed);
          void queryClient.invalidateQueries({ queryKey: SEMANTIC_STATUS_KEY });
        }
      }),
      events.semanticIndexProgress.listen(({ payload }) => {
        queryClient.setQueryData<SemanticStatus>(
          SEMANTIC_STATUS_KEY,
          (current) =>
            current
              ? { ...current, indexing: payload.indexing, index: payload.index }
              : current,
        );
      }),
    ];
    return () => {
      for (const unlisten of unlisteners) void unlisten.then((stop) => stop());
    };
  }, [queryClient]);

  return { status: status.data, downloadPercent, downloadError };
}

/** On, and the model is in place to embed a query. */
export function useSemanticSearchReady(): boolean {
  const enabled = useConfigValue("semantic_search");
  const { data } = useQuery({
    queryKey: SEMANTIC_STATUS_KEY,
    queryFn: loadStatus,
    enabled,
  });
  return enabled && data?.downloaded === true;
}

export async function isSemanticSearchEnabled(): Promise<boolean> {
  return resolveConfigValue("semantic_search", await getStoredSettingValues());
}

export async function searchByMeaning(
  input: SemanticSearchInput,
): Promise<SemanticSearchPage> {
  const result = await commands.search(input);
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}
