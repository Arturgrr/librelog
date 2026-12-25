import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useMemo,
  useState,
} from "react";

import { CaretDown, CaretRight, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Textarea } from "@anlg/ui/components/ui/textarea";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import type { TranscriptWordSelection } from "./renderer/selection";

import { useAudioPlayer } from "~/audio-player";
import { executeTransaction, useLiveQuery } from "~/db";
import { jumpTranscriptTo } from "~/session/chapters/jump";
import { formatTimestamp } from "~/session/chapters/rules";
import {
  GlassDialogCancelButton,
  GlassDialogContent,
} from "~/shared/ui/glass-dialog";

export type TranscriptHighlight = {
  id: string;
  start_ms: number;
  end_ms: number;
  text: string;
  comment: string;
};

const EMPTY: TranscriptHighlight[] = [];

function useTranscriptHighlights(sessionId: string) {
  const { data = EMPTY } = useLiveQuery<
    TranscriptHighlight,
    TranscriptHighlight[]
  >({
    sql: `SELECT id, start_ms, end_ms, text, comment
          FROM transcript_highlights
          WHERE session_id = ?
          ORDER BY start_ms, created_at, id`,
    params: [sessionId],
    enabled: sessionId.length > 0,
    mapRows: (rows) => rows,
  });
  return data;
}

type HighlightsContextValue = {
  highlights: TranscriptHighlight[];
  request: (selection: TranscriptWordSelection) => void;
};

const HighlightsContext = createContext<HighlightsContextValue | null>(null);

/** Whether a time on the session's timeline falls in a highlighted moment. */
export function useTranscriptHighlightRanges() {
  const highlights = useContext(HighlightsContext)?.highlights ?? EMPTY;
  return useCallback(
    (ms: number) =>
      highlights.some(
        (highlight) => ms >= highlight.start_ms && ms <= highlight.end_ms,
      ),
    [highlights],
  );
}

export function useRequestTranscriptHighlight() {
  const request = useContext(HighlightsContext)?.request;
  return useCallback(
    (selection: TranscriptWordSelection) => request?.(selection),
    [request],
  );
}

export function TranscriptHighlightsProvider({
  sessionId,
  children,
}: {
  sessionId: string;
  children: ReactNode;
}) {
  const highlights = useTranscriptHighlights(sessionId);
  const [pending, setPending] = useState<TranscriptWordSelection | null>(null);
  const value = useMemo(
    () => ({ highlights, request: setPending }),
    [highlights],
  );

  return (
    <HighlightsContext.Provider value={value}>
      {children}
      {pending && (
        <HighlightDialog
          sessionId={sessionId}
          selection={pending}
          onClose={() => setPending(null)}
        />
      )}
    </HighlightsContext.Provider>
  );
}

function HighlightDialog({
  sessionId,
  selection,
  onClose,
}: {
  sessionId: string;
  selection: TranscriptWordSelection;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const save = useMutation({
    mutationFn: (comment: string) =>
      executeTransaction([
        {
          sql: `INSERT INTO transcript_highlights
                  (id, session_id, start_ms, end_ms, text, comment)
                VALUES (?, ?, ?, ?, ?, ?)`,
          params: [
            crypto.randomUUID(),
            sessionId,
            Math.round(selection.startMs),
            Math.round(Math.max(selection.endMs ?? 0, selection.startMs)),
            selection.text,
            comment.trim(),
          ],
        },
      ]),
    onSuccess: onClose,
    onError: () => toast.error(t`Something went wrong`),
  });
  const form = useForm({
    defaultValues: { comment: "" },
    onSubmit: ({ value }) => save.mutateAsync(value.comment),
  });

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <GlassDialogContent className="max-w-[420px]">
        <form
          className="flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            void form.handleSubmit();
          }}
        >
          <DialogHeader className="gap-1 text-left sm:text-left">
            <DialogTitle className="text-foreground text-[13px] leading-5 font-semibold tracking-normal">
              <Trans>Highlight</Trans>
            </DialogTitle>
            <DialogDescription className="line-clamp-3 text-xs">
              {selection.text}
            </DialogDescription>
          </DialogHeader>
          <form.Field name="comment">
            {(field) => (
              <Textarea
                autoFocus
                rows={3}
                placeholder={t`Add a comment (optional)`}
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && (event.metaKey || event.ctrlKey))
                    void form.handleSubmit();
                }}
                className="text-sm"
              />
            )}
          </form.Field>
          <DialogFooter>
            <GlassDialogCancelButton type="button" onClick={onClose}>
              <Trans>Cancel</Trans>
            </GlassDialogCancelButton>
            <Button size="sm" type="submit" disabled={save.isPending}>
              <Trans>Highlight</Trans>
            </Button>
          </DialogFooter>
        </form>
      </GlassDialogContent>
    </Dialog>
  );
}

/** The note's highlighted moments; picking one jumps the transcript there. */
export function TranscriptHighlights({
  sessionId,
  recording,
}: {
  sessionId: string;
  recording: boolean;
}) {
  const highlights = useContext(HighlightsContext)?.highlights ?? EMPTY;
  if (highlights.length === 0) return null;
  return (
    <HighlightList
      sessionId={sessionId}
      recording={recording}
      highlights={highlights}
    />
  );
}

function HighlightList({
  sessionId,
  recording,
  highlights,
}: {
  sessionId: string;
  recording: boolean;
  highlights: TranscriptHighlight[];
}) {
  const { t } = useLingui();
  const { audioExists, seek, start } = useAudioPlayer();
  const [open, setOpen] = useState(true);
  const remove = useMutation({
    mutationFn: (id: string) =>
      executeTransaction([
        { sql: "DELETE FROM transcript_highlights WHERE id = ?", params: [id] },
      ]),
    onError: () => toast.error(t`Something went wrong`),
  });

  const jump = (ms: number) => {
    jumpTranscriptTo(sessionId, ms);
    if (audioExists && !recording) {
      seek(ms / 1000);
      start();
    }
  };

  return (
    <nav
      aria-label={t`Highlights`}
      className="note-column border-border/60 border-b py-2 text-sm"
    >
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
        className={cn([
          "text-muted-foreground hover:text-foreground flex items-center gap-1",
          "text-xs font-medium",
        ])}
      >
        {open ? (
          <CaretDown aria-hidden="true" className="size-3" />
        ) : (
          <CaretRight aria-hidden="true" className="size-3" />
        )}
        {t`Highlights`}
        <span className="tabular-nums">({highlights.length})</span>
      </button>
      {open && (
        <ol className="mt-1 max-h-40 overflow-y-auto">
          {highlights.map((highlight) => (
            <li key={highlight.id} className="group flex items-start gap-1">
              <button
                type="button"
                onClick={() => jump(highlight.start_ms)}
                className={cn([
                  "flex min-w-0 flex-1 items-baseline gap-2 rounded px-1 py-0.5 text-left",
                  "hover:bg-muted/55 focus-visible:bg-muted/55 focus-visible:outline-none",
                ])}
              >
                <span className="text-muted-foreground shrink-0 text-xs tabular-nums">
                  {formatTimestamp(highlight.start_ms)}
                </span>
                <span className="min-w-0 truncate">{highlight.text}</span>
                {highlight.comment && (
                  <span className="text-muted-foreground max-w-[40%] truncate">
                    {highlight.comment}
                  </span>
                )}
              </button>
              <button
                type="button"
                aria-label={t`Remove highlight`}
                disabled={remove.isPending}
                onClick={() => remove.mutate(highlight.id)}
                className={cn([
                  "text-muted-foreground hover:text-foreground mt-0.5 rounded p-0.5",
                  "opacity-0 group-hover:opacity-100 focus-visible:opacity-100",
                ])}
              >
                <X className="size-3" />
              </button>
            </li>
          ))}
        </ol>
      )}
    </nav>
  );
}
