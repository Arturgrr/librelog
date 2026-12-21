import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";

import { commands as fsSyncCommands } from "@anlg/plugin-fs-sync";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";

import { formatClock, trimRange } from "./trim-time";

import { useAudioTime } from "~/audio-player/provider";
import {
  GlassDialogCancelButton,
  GlassDialogContent,
} from "~/shared/ui/glass-dialog";

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
) {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * Cuts the recording down to one stretch. The original stays aside until you
 * keep the cut or undo it, so a wrong cut never loses audio. The same range
 * can instead be saved as a separate clip, leaving the recording whole.
 */
export function TrimRecordingDialog({
  sessionId,
  open,
  onOpenChange,
}: {
  sessionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const time = useAudioTime();
  const durationMs = Math.round(time.total * 1000);
  const pendingKey = ["audio", sessionId, "trim-pending"];
  const pending = useQuery({
    queryKey: pendingKey,
    queryFn: async () =>
      unwrap(await fsSyncCommands.audioTrimPending(sessionId)),
  });
  const refreshAudio = () =>
    queryClient.invalidateQueries({ queryKey: ["audio", sessionId] });

  const trim = useMutation({
    mutationFn: async (range: { startMs: number; endMs: number }) =>
      unwrap(
        await fsSyncCommands.audioTrim(sessionId, range.startMs, range.endMs),
      ),
    onSuccess: refreshAudio,
  });
  const keep = useMutation({
    mutationFn: async () =>
      unwrap(await fsSyncCommands.audioTrimKeep(sessionId)),
    onSuccess: async () => {
      await refreshAudio();
      onOpenChange(false);
    },
  });
  const undo = useMutation({
    mutationFn: async () =>
      unwrap(await fsSyncCommands.audioTrimUndo(sessionId)),
    onSuccess: refreshAudio,
  });
  const clip = useMutation({
    mutationFn: async (range: { startMs: number; endMs: number }) => {
      const stamp = (ms: number) => formatClock(ms).replace(/:/g, "-");
      const target = await save({
        defaultPath: `${t`Clip`} ${stamp(range.startMs)}–${stamp(range.endMs)}.mp3`,
        filters: [{ name: "MP3", extensions: ["mp3"] }],
      });
      if (!target) return false;
      unwrap(
        await fsSyncCommands.audioExportClip(
          sessionId,
          range.startMs,
          range.endMs,
          target,
        ),
      );
      return true;
    },
  });
  const busy =
    trim.isPending || keep.isPending || undo.isPending || clip.isPending;

  const form = useForm({
    defaultValues: { start: formatClock(0), end: formatClock(durationMs) },
    onSubmit: ({ value }) => {
      const range = trimRange(value.start, value.end, durationMs);
      if ("startMs" in range) trim.mutate(range);
    },
  });

  const rangeError = (start: string, end: string) => {
    const range = trimRange(start, end, durationMs);
    if (!("error" in range)) return null;
    return {
      invalid: t`Write times like 1:30 or 90.`,
      empty: t`The end must come after the start.`,
      whole: t`That is the whole recording.`,
    }[range.error];
  };
  const failure = trim.error ?? keep.error ?? undo.error ?? clip.error;

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!busy) onOpenChange(nextOpen);
      }}
    >
      <GlassDialogContent className="max-w-[420px]">
        <DialogHeader className="gap-1 text-left sm:text-left">
          <DialogTitle className="text-foreground text-[13px] leading-5 font-semibold tracking-normal">
            <Trans>Trim or clip recording</Trans>
          </DialogTitle>
          <DialogDescription className="text-xs">
            {pending.data ? (
              <Trans>
                The recording is trimmed and the original is kept aside. Keep
                the trimmed version to delete the original, or undo to bring it
                back. The transcript keeps its timing: transcribe again if you
                cut the start.
              </Trans>
            ) : (
              <Trans>
                Keep only the part between these times. You can listen to the
                result before the original is deleted.
              </Trans>
            )}
          </DialogDescription>
        </DialogHeader>

        {pending.data ? (
          <DialogFooter className="grid grid-cols-2 gap-2 sm:grid-cols-2 sm:justify-normal">
            <GlassDialogCancelButton
              disabled={busy}
              onClick={() => undo.mutate()}
            >
              <Trans>Undo trim</Trans>
            </GlassDialogCancelButton>
            <Button
              type="button"
              className="h-7 px-3"
              disabled={busy}
              onClick={() => keep.mutate()}
            >
              <Trans>Keep trimmed</Trans>
            </Button>
          </DialogFooter>
        ) : (
          <form
            className="flex flex-col gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              void form.handleSubmit();
            }}
          >
            <div className="grid grid-cols-2 gap-3">
              {(["start", "end"] as const).map((name) => (
                <form.Field key={name} name={name}>
                  {(field) => (
                    <label className="flex flex-col gap-1 text-xs">
                      <span className="text-muted-foreground">
                        {name === "start" ? (
                          <Trans>Start</Trans>
                        ) : (
                          <Trans>End</Trans>
                        )}
                      </span>
                      <Input
                        value={field.state.value}
                        onChange={(event) =>
                          field.handleChange(event.target.value)
                        }
                        className="h-7"
                      />
                      <button
                        type="button"
                        className="text-muted-foreground self-start text-[11px] underline-offset-2 hover:underline"
                        onClick={() =>
                          field.handleChange(formatClock(time.current * 1000))
                        }
                      >
                        <Trans>Use playback position</Trans>
                      </button>
                    </label>
                  )}
                </form.Field>
              ))}
            </div>
            <form.Subscribe
              selector={(state) => [state.values.start, state.values.end]}
            >
              {([start, end]) => {
                const error = rangeError(start, end);
                return (
                  <>
                    {error && (
                      <p className="text-muted-foreground text-xs">{error}</p>
                    )}
                    <button
                      type="button"
                      className="text-muted-foreground self-start text-xs underline-offset-2 hover:underline disabled:opacity-50"
                      disabled={busy || error !== null || durationMs === 0}
                      onClick={() => {
                        const range = trimRange(start, end, durationMs);
                        if ("startMs" in range) clip.mutate(range);
                      }}
                    >
                      {clip.isPending ? (
                        <Trans>Saving clip…</Trans>
                      ) : clip.data ? (
                        <Trans>Clip saved. Save another…</Trans>
                      ) : (
                        <Trans>Save this part as a clip…</Trans>
                      )}
                    </button>
                    <DialogFooter className="grid grid-cols-2 gap-2 sm:grid-cols-2 sm:justify-normal">
                      <GlassDialogCancelButton
                        disabled={busy}
                        onClick={() => onOpenChange(false)}
                      >
                        <Trans>Cancel</Trans>
                      </GlassDialogCancelButton>
                      <Button
                        type="submit"
                        className="h-7 px-3"
                        disabled={busy || error !== null || durationMs === 0}
                      >
                        {trim.isPending ? (
                          <Trans>Trimming…</Trans>
                        ) : (
                          <Trans>Trim</Trans>
                        )}
                      </Button>
                    </DialogFooter>
                  </>
                );
              }}
            </form.Subscribe>
          </form>
        )}
        {failure && (
          <p role="alert" className="text-destructive text-xs">
            {failure.message}
          </p>
        )}
      </GlassDialogContent>
    </Dialog>
  );
}
