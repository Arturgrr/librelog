import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";

import { commands } from "@anlg/plugin-semantic-search";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  SEMANTIC_STATUS_KEY,
  useSemanticSearchStatus,
} from "~/search/semantic";
import { formatSize } from "~/settings/general/storage/disk-usage";
import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

export function SearchByMeaning() {
  const { t, i18n } = useLingui();
  const queryClient = useQueryClient();
  const enabled = useConfigValue("semantic_search");
  const setEnabled = useSetSettingValue("semantic_search");
  const { status, downloadPercent, downloadError } = useSemanticSearchStatus();
  const refresh = () =>
    queryClient.invalidateQueries({ queryKey: SEMANTIC_STATUS_KEY });

  const download = useMutation({
    mutationFn: async () => {
      const result = await commands.downloadModel();
      if (result.status === "error") throw new Error(result.error);
    },
    onSettled: refresh,
  });
  const remove = useMutation({
    mutationFn: async () => {
      const result = await commands.deleteModel();
      if (result.status === "error") throw new Error(result.error);
    },
    onSuccess: () => setEnabled(false),
    onError: () => toast.error(t`Could not delete the model and index.`),
    onSettled: refresh,
  });

  const size = status ? formatSize(status.modelSizeBytes, i18n.locale) : "";
  const failure = downloadError ?? download.error?.message ?? null;
  const missing = status !== undefined && !status.downloaded;

  return (
    <section className="flex flex-col gap-4">
      <div>
        <h2 className="font-sans text-lg font-semibold">
          <Trans>Search by meaning</Trans>
        </h2>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Find meetings by what they were about, even without the exact words,
            in the search bar, the chat, the CLI and MCP. A model runs on your
            computer to index your notes, summaries and transcripts; nothing is
            sent anywhere. Sensitive meetings are never indexed.
          </Trans>
        </p>
      </div>
      <SettingSwitchRow
        id="semantic-search"
        title={<Trans>Search by meaning</Trans>}
        description={
          status ? (
            <Trans>
              Downloads {status.modelName} ({size}) when turned on.
            </Trans>
          ) : undefined
        }
        checked={enabled}
        onChange={(checked) => {
          setEnabled(checked);
          if (checked && missing && !status.downloading) download.mutate();
        }}
      />
      {enabled && status && (
        <div className="text-muted-foreground flex items-center gap-3 text-xs">
          <span className="min-w-0 flex-1" aria-live="polite">
            {downloadPercent !== null ? (
              <Trans>Downloading the model… {downloadPercent}%</Trans>
            ) : failure ? (
              <Trans>Couldn’t download the model: {failure}</Trans>
            ) : missing ? (
              <Trans>The model isn’t downloaded yet.</Trans>
            ) : status.indexing ? (
              <Trans>
                Indexing meetings… {status.index.indexed_meetings} of{" "}
                {status.index.total_meetings}
              </Trans>
            ) : (
              <Trans>
                {status.index.indexed_meetings} of {status.index.total_meetings}{" "}
                meetings indexed
              </Trans>
            )}
          </span>
          {missing && downloadPercent === null && (
            <Button
              size="sm"
              variant="outline"
              disabled={download.isPending}
              onClick={() => download.mutate()}
            >
              {failure ? <Trans>Try again</Trans> : <Trans>Download</Trans>}
            </Button>
          )}
        </div>
      )}
      {status?.downloaded && (
        <div>
          <Button
            size="sm"
            variant="outline"
            disabled={remove.isPending}
            onClick={() => remove.mutate()}
            aria-label={t`Delete the search by meaning model and index`}
          >
            <Trans>Delete model and index</Trans>
          </Button>
        </div>
      )}
    </section>
  );
}
