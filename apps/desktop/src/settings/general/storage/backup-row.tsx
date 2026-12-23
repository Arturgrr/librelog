import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { Channel } from "@tauri-apps/api/core";
import { open as selectFile, save } from "@tauri-apps/plugin-dialog";
import { useState } from "react";

import {
  commands as libraryCommands,
  type Progress,
} from "@anlg/plugin-library";
import { Archive } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";

import { JobProgress } from "../job-progress";
import { BackupLeftOut } from "./backup-counts";
import { formatSize } from "./disk-usage";
import { RestoreBackupDialog } from "./restore-dialog";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { unwrap } from "~/shared/unwrap";

const EXTENSION = "librelog-backup";

export function BackupRow() {
  const { t, i18n } = useLingui();
  const [recordings, setRecordings] = useState(true);
  const [captures, setCaptures] = useState(true);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [restoring, setRestoring] = useState<string | null>(null);
  const filters = [{ name: t`Librelog backup`, extensions: [EXTENSION] }];

  const backUp = useMutation({
    mutationFn: async () => {
      const day = new Date().toLocaleDateString("sv-SE");
      const path = await save({
        defaultPath: `librelog-${day}.${EXTENSION}`,
        filters,
      });
      if (!path) return undefined;
      const events = new Channel<Progress>();
      events.onmessage = setProgress;
      setProgress({ phase: "reading", doneBytes: 0, totalBytes: 0 });
      return unwrap(
        await libraryCommands.createBackup(
          path,
          { recordings, captures },
          events,
        ),
      );
    },
    onSettled: () => setProgress(null),
  });
  const choose = useMutation({
    // Any file: one renamed or sent through a chat can lose its extension.
    mutationFn: () => selectFile({ multiple: false, directory: false }),
    onSuccess: (path) => {
      if (path) setRestoring(path);
    },
  });

  return (
    <div className="flex flex-col gap-2 px-2" data-setting-id="backup">
      <div className="flex items-center gap-2">
        <Archive className="text-muted-foreground size-4 shrink-0" />
        <div className="min-w-0">
          <p className="text-sm font-medium">
            <Trans>Backup</Trans>
          </p>
          <p className="text-muted-foreground text-xs">
            <Trans>
              Save your notes, transcripts, recordings and settings to one file.
              API keys and passwords are never in it. The file is not encrypted,
              so keep it somewhere only you can open.
            </Trans>
          </p>
        </div>
      </div>
      {progress ? (
        <JobProgress
          label={
            progress.phase === "finishing" ? t`Finishing…` : t`Backing up…`
          }
          done={progress.doneBytes}
          total={progress.totalBytes}
        />
      ) : (
        <>
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            <label className="flex items-center gap-2 text-xs">
              <Checkbox
                checked={recordings}
                onCheckedChange={(checked) => setRecordings(checked === true)}
              />
              <Trans>Include audio</Trans>
            </label>
            <label className="flex items-center gap-2 text-xs">
              <Checkbox
                checked={captures}
                onCheckedChange={(checked) => setCaptures(checked === true)}
              />
              <Trans>Include screen captures and annotations</Trans>
            </label>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={backUp.isPending}
              onClick={() => backUp.mutate()}
            >
              <Trans>Back up…</Trans>
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={backUp.isPending || choose.isPending}
              onClick={() => choose.mutate()}
            >
              <Trans>Restore from a backup…</Trans>
            </Button>
          </div>
        </>
      )}
      {backUp.data && (
        <div role="status" className="flex flex-col gap-1">
          <p className="text-muted-foreground text-xs">
            <Plural
              value={backUp.data.counts.notes}
              one="Backup saved with # note"
              other="Backup saved with # notes"
            />{" "}
            ({formatSize(backUp.data.bytes, i18n.locale)})
          </p>
          <BackupLeftOut leftOut={backUp.data.leftOut} />
        </div>
      )}
      {backUp.data === null && (
        <p className="text-muted-foreground text-xs" role="status">
          <Trans>Stopped. No backup was saved.</Trans>
        </p>
      )}
      {backUp.error && (
        <p role="alert" className="text-danger text-xs">
          {localizeExternalMessage(backUp.error.message)}
        </p>
      )}
      <RestoreBackupDialog
        path={restoring}
        onClose={() => setRestoring(null)}
      />
    </div>
  );
}
