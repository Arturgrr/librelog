import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { commands as transcriptionCommands } from "@anlg/plugin-transcription";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { toast } from "@anlg/ui/components/ui/toast";

import { executeTransaction, useLiveQuery } from "~/db";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { GlassDialogContent } from "~/shared/ui/glass-dialog";

type TranscriptVersion = {
  id: string;
  reason: string;
  provider: string;
  model: string;
  created_at: string;
};

const EMPTY: TranscriptVersion[] = [];

export function useTranscriptVersions(sessionId: string) {
  const { data = EMPTY } = useLiveQuery<TranscriptVersion, TranscriptVersion[]>(
    {
      sql: `SELECT id, reason, provider, model, created_at
            FROM transcript_versions
            WHERE session_id = ?
            ORDER BY created_at DESC, rowid DESC`,
      params: [sessionId],
      enabled: sessionId.length > 0,
      mapRows: (rows) => rows,
    },
  );
  return data;
}

/**
 * Clears a note's whole transcript after a confirmation. The transcript is
 * kept as a version and the recording stays, so it can come back either way.
 */
export function ClearTranscriptDialog({
  sessionId,
  onClose,
}: {
  sessionId: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const clear = useMutation({
    mutationFn: async () => {
      const result =
        await transcriptionCommands.clearSessionTranscript(sessionId);
      if (result.status === "error") throw new Error(result.error);
    },
    onSuccess: () => {
      onClose();
      toast.success(t`Transcript cleared`, {
        description: t`It was kept in the transcript's versions.`,
      });
    },
    onError: (error) => {
      toast.error(t`The transcript could not be cleared`, {
        description: error.message,
      });
    },
  });

  return (
    <DestructiveConfirmationDialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={<Trans>Clear the whole transcript?</Trans>}
      description={
        <Trans>
          Every line of this note's transcript is removed. The recording stays,
          so you can transcribe it again, and the transcript is kept in its
          versions.
        </Trans>
      }
      confirmLabel={<Trans>Clear transcript</Trans>}
      isPending={clear.isPending}
      onConfirm={() => clear.mutate()}
    />
  );
}

export function TranscriptVersionsDialog({
  sessionId,
  onClose,
}: {
  sessionId: string;
  onClose: () => void;
}) {
  const { t, i18n } = useLingui();
  const versions = useTranscriptVersions(sessionId);
  const [deleting, setDeleting] = useState<TranscriptVersion | null>(null);
  const restore = useMutation({
    mutationFn: async (versionId: string) => {
      const result =
        await transcriptionCommands.restoreTranscriptVersion(versionId);
      if (result.status === "error") throw new Error(result.error);
    },
    onSuccess: () => {
      onClose();
      toast.success(t`Switched to the earlier transcript`, {
        description: t`The transcript it replaced is now a version.`,
      });
    },
    onError: (error) => {
      toast.error(t`Could not switch transcripts`, {
        description: error.message,
      });
    },
  });
  const remove = useMutation({
    mutationFn: (versionId: string) =>
      executeTransaction([
        {
          sql: "DELETE FROM transcript_versions WHERE id = ?",
          params: [versionId],
        },
      ]),
    onSuccess: () => setDeleting(null),
    onError: () => toast.error(t`Something went wrong`),
  });
  const reasons: Record<string, string> = {
    retranscribed: t`Before re-transcribing`,
    cleared: t`Cleared`,
    replaced: t`Before switching versions`,
  };

  return (
    <>
      <Dialog open onOpenChange={(open) => !open && onClose()}>
        <GlassDialogContent className="max-w-[460px]">
          <DialogHeader className="gap-1 text-left sm:text-left">
            <DialogTitle className="text-foreground text-[13px] leading-5 font-semibold tracking-normal">
              <Trans>Transcript versions</Trans>
            </DialogTitle>
            <DialogDescription className="text-xs">
              <Trans>
                Earlier transcripts of this note. Switching to one keeps the
                current transcript as a version.
              </Trans>
            </DialogDescription>
          </DialogHeader>
          {versions.length === 0 ? (
            <p className="text-muted-foreground text-xs">
              <Trans>This note has no earlier transcripts.</Trans>
            </p>
          ) : (
            <ul className="flex max-h-72 flex-col gap-1 overflow-y-auto">
              {versions.map((version) => (
                <li
                  key={version.id}
                  className="border-border/60 flex items-center gap-2 rounded-md border px-2 py-1.5 text-xs"
                >
                  <div className="flex min-w-0 flex-1 flex-col">
                    <span className="font-medium">
                      {new Date(version.created_at).toLocaleString(
                        i18n.locale,
                        { dateStyle: "medium", timeStyle: "short" },
                      )}
                    </span>
                    <span className="text-muted-foreground truncate">
                      {[
                        reasons[version.reason],
                        version.model || version.provider || t`Unknown model`,
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                    </span>
                  </div>
                  <Button
                    size="sm"
                    variant="outline"
                    className="h-7 px-2"
                    disabled={restore.isPending}
                    onClick={() => restore.mutate(version.id)}
                  >
                    <Trans>Switch to this</Trans>
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    className="text-danger h-7 px-2"
                    disabled={restore.isPending}
                    onClick={() => setDeleting(version)}
                  >
                    <Trans>Delete</Trans>
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </GlassDialogContent>
      </Dialog>
      <DestructiveConfirmationDialog
        open={deleting !== null}
        onOpenChange={(next) => {
          if (!next) setDeleting(null);
        }}
        title={<Trans>Delete this transcript version?</Trans>}
        description={<Trans>It cannot be brought back.</Trans>}
        confirmLabel={<Trans>Delete</Trans>}
        isPending={remove.isPending}
        onConfirm={() => deleting && remove.mutate(deleting.id)}
      />
    </>
  );
}
