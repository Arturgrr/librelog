import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { commands as localLlmCommands } from "@anlg/plugin-local-llm";
import { commands as localSttCommands } from "@anlg/plugin-local-stt";
import { commands as transcriptionCommands } from "@anlg/plugin-transcription";
import { Button } from "@anlg/ui/components/ui/button";

import { useTabs } from "~/store/zustand/tabs";

const DISK_USAGE_KEY = ["disk-usage"] as const;
const AGE_OPTIONS = [30, 90, 180, 365] as const;

export function formatSize(bytes: number, locale: string): string {
  const units = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return new Intl.NumberFormat(locale, {
    style: "unit",
    unit: units[unit],
    unitDisplay: "short",
    maximumFractionDigits: unit < 2 ? 0 : 1,
  }).format(value);
}

async function loadDiskUsage() {
  const [stt, llm] = await Promise.all([
    localSttCommands.modelsDir(),
    localLlmCommands.modelsDir(),
  ]);
  const folders = [
    stt.status === "ok" ? stt.data : "",
    llm.status === "ok" ? llm.data : "",
  ];
  const result = await transcriptionCommands.storageUsage(folders);
  if (result.status === "error") throw new Error(result.error);
  return {
    recordings: result.data.audio_bytes,
    database: result.data.database_bytes,
    speechModels: result.data.folder_bytes[0] ?? 0,
    aiModels: result.data.folder_bytes[1] ?? 0,
  };
}

export function DiskUsageRow() {
  const { i18n } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  const queryClient = useQueryClient();
  const [days, setDays] = useState<number>(90);
  const [confirming, setConfirming] = useState(false);
  const usage = useQuery({ queryKey: DISK_USAGE_KEY, queryFn: loadDiskUsage });
  const cleanup = useMutation({
    mutationFn: async (olderThanDays: number) => {
      const result =
        await transcriptionCommands.deleteSessionAudioOlderThan(olderThanDays);
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    onSettled: () => {
      setConfirming(false);
      void queryClient.invalidateQueries({ queryKey: DISK_USAGE_KEY });
    },
  });
  const size = (bytes: number | undefined) =>
    bytes === undefined ? "…" : formatSize(bytes, i18n.locale);

  return (
    <div className="flex flex-col gap-2 px-2" data-setting-id="disk-usage">
      <div className="flex items-center justify-between gap-3">
        <p className="text-sm font-medium">
          <Trans>Space used</Trans>
        </p>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={usage.isFetching}
          onClick={() => void usage.refetch()}
        >
          <Trans>Refresh</Trans>
        </Button>
      </div>
      <dl className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-center gap-x-3 gap-y-2 text-xs">
        <dt>
          <Trans>Recordings</Trans>
        </dt>
        <dd className="text-muted-foreground tabular-nums">
          {size(usage.data?.recordings)}
        </dd>
        <dd />
        <dt>
          <Trans>Speech models</Trans>
        </dt>
        <dd className="text-muted-foreground tabular-nums">
          {size(usage.data?.speechModels)}
        </dd>
        <dd>
          <Button
            type="button"
            variant="link"
            size="sm"
            className="h-auto p-0 text-xs"
            onClick={() =>
              openNew({ type: "settings", state: { tab: "transcription" } })
            }
          >
            <Trans>Manage</Trans>
          </Button>
        </dd>
        <dt>
          <Trans>AI models</Trans>
        </dt>
        <dd className="text-muted-foreground tabular-nums">
          {size(usage.data?.aiModels)}
        </dd>
        <dd>
          <Button
            type="button"
            variant="link"
            size="sm"
            className="h-auto p-0 text-xs"
            onClick={() =>
              openNew({ type: "settings", state: { tab: "intelligence" } })
            }
          >
            <Trans>Manage</Trans>
          </Button>
        </dd>
        <dt>
          <Trans>Notes database</Trans>
        </dt>
        <dd className="text-muted-foreground tabular-nums">
          {size(usage.data?.database)}
        </dd>
        <dd />
      </dl>
      <div className="flex flex-wrap items-center gap-2 pt-1 text-xs">
        <label className="flex items-center gap-1.5">
          <Trans>Delete recordings older than</Trans>
          <select
            className="border-input bg-background h-7 rounded-md border px-2 text-xs"
            value={days}
            onChange={(event) => {
              setDays(Number(event.target.value));
              setConfirming(false);
            }}
          >
            {AGE_OPTIONS.map((option) => (
              <option key={option} value={option}>
                <Plural value={option} one="# day" other="# days" />
              </option>
            ))}
          </select>
        </label>
        {confirming ? (
          <>
            <Button
              type="button"
              variant="destructive"
              size="sm"
              disabled={cleanup.isPending}
              onClick={() => cleanup.mutate(days)}
            >
              <Trans>Delete recordings</Trans>
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={cleanup.isPending}
              onClick={() => setConfirming(false)}
            >
              <Trans>Cancel</Trans>
            </Button>
          </>
        ) : (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              cleanup.reset();
              setConfirming(true);
            }}
          >
            <Trans>Delete…</Trans>
          </Button>
        )}
      </div>
      <p className="text-muted-foreground text-xs">
        {confirming ? (
          <Trans>
            The notes and their transcripts stay; you can no longer play,
            re-transcribe or export those recordings.
          </Trans>
        ) : (
          <Trans>Only recordings whose transcript is saved are deleted.</Trans>
        )}
      </p>
      {cleanup.isSuccess && (
        <p role="status" className="text-xs">
          <Plural
            value={cleanup.data}
            _0="No recordings to delete."
            one="Deleted # recording."
            other="Deleted # recordings."
          />
        </p>
      )}
      {(usage.error || cleanup.error) && (
        <p role="alert" className="text-danger text-xs">
          <Trans>Could not read or free the space used</Trans>
        </p>
      )}
    </div>
  );
}
