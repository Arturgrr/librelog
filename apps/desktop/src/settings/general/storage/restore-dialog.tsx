import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Channel } from "@tauri-apps/api/core";
import { useState } from "react";

import {
  commands as libraryCommands,
  type Progress,
  type RestoreReport,
} from "@anlg/plugin-library";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";

import { JobProgress } from "../job-progress";
import { BackupCounts, BackupLeftOut } from "./backup-counts";
import { formatSize } from "./disk-usage";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { useConfigValue } from "~/shared/config";
import { scheduleAutomaticRelaunch } from "~/shared/relaunch";
import { GlassDialogContent } from "~/shared/ui/glass-dialog";
import { unwrap } from "~/shared/unwrap";

// The file is chosen; what it doesn't hold is simply not added.
const EVERYTHING = { recordings: true, captures: true };

export function RestoreBackupDialog({
  path,
  onClose,
}: {
  path: string | null;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);

  return (
    <Dialog
      open={path !== null}
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      {path !== null && (
        <GlassDialogContent className="max-w-[440px]">
          <RestoreBackup
            key={path}
            path={path}
            onBusy={setBusy}
            onClose={onClose}
          />
        </GlassDialogContent>
      )}
    </Dialog>
  );
}

function RestoreBackup({
  path,
  onBusy,
  onClose,
}: {
  path: string;
  onBusy: (busy: boolean) => void;
  onClose: () => void;
}) {
  const { t, i18n } = useLingui();
  const queryClient = useQueryClient();
  const audioRetention = useConfigValue("audio_retention");
  const [progress, setProgress] = useState<Progress | null>(null);
  const events = () => {
    const channel = new Channel<Progress>();
    channel.onmessage = setProgress;
    return channel;
  };
  const preview = useQuery({
    queryKey: ["backup-preview", path],
    queryFn: async () =>
      unwrap(await libraryCommands.previewBackup(path, EVERYTHING, events())),
    gcTime: 0,
    staleTime: Infinity,
    retry: false,
    refetchOnWindowFocus: false,
  });
  const restore = useMutation({
    mutationFn: async () => {
      setProgress(null);
      return unwrap(
        await libraryCommands.restoreBackup(path, EVERYTHING, events()),
      );
    },
    onMutate: () => onBusy(true),
    onSettled: () => {
      onBusy(false);
      void queryClient.invalidateQueries();
    },
  });
  const plan = preview.data?.plan;
  const nothingToAdd =
    plan !== undefined && Object.values(plan.toAdd).every((n) => n === 0);

  if (restore.data) {
    return <Restored report={restore.data} onClose={onClose} />;
  }

  return (
    <>
      <DialogHeader>
        <DialogTitle>
          <Trans>Restore from a backup</Trans>
        </DialogTitle>
        <DialogDescription>
          <Trans>
            Adds what is missing here. Nothing you have is changed or deleted.
          </Trans>
        </DialogDescription>
      </DialogHeader>

      {preview.isPending && (
        <p role="status" className="text-muted-foreground text-xs">
          <Trans>Reading the backup…</Trans>
        </p>
      )}
      {preview.error && (
        <p role="alert" className="text-danger text-xs">
          {localizeExternalMessage(preview.error.message)}
        </p>
      )}

      {preview.data && plan && (
        <div className="flex max-h-[50vh] flex-col gap-4 overflow-y-auto">
          <section className="flex flex-col gap-2">
            <h4 className="text-xs font-medium">
              <Trans>In this backup</Trans>
            </h4>
            <p className="text-muted-foreground text-xs">
              {i18n.date(new Date(preview.data.backup.createdAt), {
                year: "numeric",
                month: "short",
                day: "numeric",
                hour: "numeric",
                minute: "2-digit",
              })}
              {" · Librelog "}
              {preview.data.backup.appVersion}
              {" · "}
              {formatSize(preview.data.backup.bytes, i18n.locale)}
            </p>
            <BackupCounts counts={preview.data.backup.counts} />
            <BackupLeftOut leftOut={preview.data.backup.leftOut} />
          </section>
          <section className="flex flex-col gap-2">
            <h4 className="text-xs font-medium">
              <Trans>Will be added</Trans>
            </h4>
            {nothingToAdd ? (
              <p className="text-muted-foreground text-xs">
                <Trans>Everything in this backup is already here.</Trans>
              </p>
            ) : (
              <>
                <BackupCounts counts={plan.toAdd} />
                {plan.titles.length > 0 && (
                  <p className="text-muted-foreground line-clamp-3 text-xs">
                    {plan.titles
                      .map((title) => title || t`Untitled`)
                      .join(" · ")}
                  </p>
                )}
              </>
            )}
            <DeletedHere count={plan.deletedHere} />
            {plan.toAdd.recordings > 0 && audioRetention !== "forever" && (
              <p className="text-muted-foreground text-xs">
                <Trans>
                  Your settings delete old audio, so recordings past that age
                  are deleted again after restoring. To keep them, set Audio
                  file retention to Forever first.
                </Trans>
              </p>
            )}
          </section>
        </div>
      )}

      {restore.isPending && (
        <JobProgress
          label={t`Restoring…`}
          done={progress?.doneBytes ?? 0}
          total={progress?.totalBytes ?? 0}
        />
      )}
      {restore.error && (
        <p role="alert" className="text-danger text-xs">
          {localizeExternalMessage(restore.error.message)}
        </p>
      )}

      {!restore.isPending && (
        <DialogFooter>
          <Button type="button" variant="outline" size="sm" onClick={onClose}>
            {nothingToAdd ? <Trans>Close</Trans> : <Trans>Cancel</Trans>}
          </Button>
          {plan && !nothingToAdd && (
            <Button type="button" size="sm" onClick={() => restore.mutate()}>
              <Trans>Restore</Trans>
            </Button>
          )}
        </DialogFooter>
      )}
    </>
  );
}

function DeletedHere({ count }: { count: number }) {
  if (count === 0) return null;
  return (
    <p className="text-muted-foreground text-xs">
      <Plural
        value={count}
        one="# note you deleted here stays deleted. If it is in the Trash, you can restore it from there."
        other="# notes you deleted here stay deleted. Those in the Trash can be restored from there."
      />
    </p>
  );
}

function Restored({
  report,
  onClose,
}: {
  report: RestoreReport;
  onClose: () => void;
}) {
  const nothing = Object.values(report.added).every((count) => count === 0);

  return (
    <>
      <DialogHeader>
        <DialogTitle>
          {report.stopped ? (
            <Trans>Restore stopped</Trans>
          ) : (
            <Trans>Restore finished</Trans>
          )}
        </DialogTitle>
        <DialogDescription>
          {report.stopped ? (
            <Trans>
              What was added stays. Restore the same file again to add the rest.
            </Trans>
          ) : nothing ? (
            <Trans>Nothing was missing.</Trans>
          ) : (
            <Trans>This was added:</Trans>
          )}
        </DialogDescription>
      </DialogHeader>
      <div className="flex max-h-[50vh] flex-col gap-3 overflow-y-auto">
        <BackupCounts counts={report.added} />
        <DeletedHere count={report.deletedHere} />
        {report.failures.length > 0 && (
          <div role="alert" className="flex flex-col gap-1 text-xs">
            <p className="text-danger">
              <Plural
                value={report.failures.length}
                one="# item could not be restored:"
                other="# items could not be restored:"
              />
            </p>
            <ul className="text-muted-foreground flex flex-col gap-1">
              {report.failures.map((failure, index) => (
                <li key={index} className="break-words">
                  {failure.what}: {localizeExternalMessage(failure.reason)}
                </li>
              ))}
            </ul>
          </div>
        )}
        {report.added.settings > 0 && (
          <p className="text-muted-foreground text-xs">
            <Trans>Restart Librelog to use the restored settings.</Trans>
          </p>
        )}
      </div>
      <DialogFooter>
        <Button type="button" variant="outline" size="sm" onClick={onClose}>
          <Trans>Close</Trans>
        </Button>
        {report.added.settings > 0 && (
          <Button
            type="button"
            size="sm"
            onClick={() => void scheduleAutomaticRelaunch()}
          >
            <Trans>Restart now</Trans>
          </Button>
        )}
      </DialogFooter>
    </>
  );
}
