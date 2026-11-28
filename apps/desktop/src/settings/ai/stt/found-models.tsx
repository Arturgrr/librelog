import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import {
  commands as localSttCommands,
  type FoundSttModel,
} from "@anlg/plugin-local-stt";
import { CircleNotch } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import type { SttModelEntry } from "./catalog";
import { selectLocalModelFile } from "./local-file-model";
import { displayModelLabel, formatModelSize, sttModelQueries } from "./shared";

import { Chip } from "~/settings/ai/shared/chip";
import { DetailSection } from "~/settings/ai/shared/provider-detail";

const FOUND_MODELS_QUERY_KEY = ["local-stt", "found-models"] as const;

/**
 * Speech model files in the Hugging Face cache. `catalog` lists the ones that
 * are a transcribe.cpp model Librelog offers, checked against its SHA-256
 * and then used as that model; otherwise the other files, used in place
 * without a check.
 */
export function FoundModels({
  catalog,
  onSelect,
}: {
  catalog: readonly SttModelEntry[] | null;
  onSelect: (provider: string, model: string) => void;
}) {
  const found = useQuery({
    queryKey: FOUND_MODELS_QUERY_KEY,
    queryFn: async () => {
      const result = await localSttCommands.findCachedModels();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    staleTime: 60_000,
  });
  const shown = (found.data ?? []).filter((file) =>
    catalog ? file.model !== null : file.model === null,
  );
  if (shown.length === 0) return null;

  return (
    <DetailSection title={<Trans>Found on this computer</Trans>}>
      <ul className="flex flex-col gap-2">
        {shown.map((file) => (
          <FoundModelRow
            key={file.path}
            file={file}
            entry={catalog?.find(({ id }) => id === file.model)}
            onSelect={onSelect}
          />
        ))}
      </ul>
      <p className="text-faint text-xs">
        {catalog ? (
          <Trans>
            From the Hugging Face cache. Librelog checks each file against the
            one it downloads before adding it to its models, so nothing is
            downloaded again.
          </Trans>
        ) : (
          <Trans>
            From the Hugging Face cache. Librelog uses these files where they
            are and cannot check them; use only files you trust.
          </Trans>
        )}
      </p>
    </DetailSection>
  );
}

function FoundModelRow({
  file,
  entry,
  onSelect,
}: {
  file: FoundSttModel;
  entry: SttModelEntry | undefined;
  onSelect: (provider: string, model: string) => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const model = file.model;
  const use = useMutation({
    mutationFn: async () => {
      if (!model) {
        await selectLocalModelFile(file.path);
        return;
      }
      const result = await localSttCommands.useCachedModel(file.path, model);
      if (result.status === "error") throw new Error(result.error);
      await queryClient.invalidateQueries({
        queryKey: sttModelQueries.isDownloaded(model).queryKey,
      });
      onSelect("gguf", model);
    },
    onError: (error) => {
      toast.error(t`Could not use the model file`, {
        description: error instanceof Error ? error.message : String(error),
      });
    },
  });
  const name = entry
    ? displayModelLabel(entry.id, entry.displayName)
    : file.fileName;
  const downloaded = entry?.isDownloaded ?? false;

  return (
    <li className="flex min-w-0 items-center gap-2">
      <div className="flex min-w-0 flex-1 flex-col">
        <span className="flex min-w-0 items-center gap-2">
          <span className="truncate text-sm">{name}</span>
          {model ? null : (
            <Chip title={t`Librelog has no checksum for this file.`}>
              <Trans>Not verified</Trans>
            </Chip>
          )}
        </span>
        <span
          className="text-faint truncate font-mono text-[11px]"
          title={file.path}
        >
          {file.repository} · {formatModelSize(file.sizeBytes)} ·{" "}
          {file.format.toUpperCase()}
        </span>
      </div>
      {downloaded ? (
        <span className="text-muted-foreground text-xs">
          <Trans>Already downloaded</Trans>
        </span>
      ) : (
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={use.isPending}
          onClick={() => use.mutate()}
        >
          {use.isPending ? (
            <>
              <CircleNotch className="size-3.5 animate-spin" aria-hidden />
              {model ? <Trans>Checking…</Trans> : <Trans>Loading…</Trans>}
            </>
          ) : model ? (
            <Trans>Use without downloading</Trans>
          ) : (
            <Trans>Use this file</Trans>
          )}
        </Button>
      )}
    </li>
  );
}
