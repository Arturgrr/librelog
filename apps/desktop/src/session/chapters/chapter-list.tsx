import { useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { CaretDown, CaretRight } from "@anlg/ui/components/icons";
import { cn } from "@anlg/utils";

import { jumpTranscriptTo } from "./jump";
import { formatTimestamp } from "./rules";
import { useSessionChapters } from "./storage";

import { useAudioPlayer } from "~/audio-player";

export function TranscriptChapters({
  sessionId,
  recording,
}: {
  sessionId: string;
  recording: boolean;
}) {
  const { t } = useLingui();
  const { chapters } = useSessionChapters(sessionId);
  const { audioExists, seek, start } = useAudioPlayer();
  const [open, setOpen] = useState(true);

  if (chapters.length === 0) return null;

  const jump = (ms: number) => {
    jumpTranscriptTo(sessionId, ms);
    if (audioExists && !recording) {
      seek(ms / 1000);
      start();
    }
  };

  return (
    <nav
      aria-label={t`Chapters`}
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
        {t`Chapters`}
        <span className="tabular-nums">({chapters.length})</span>
      </button>
      {open && (
        <ol className="mt-1 max-h-40 overflow-y-auto">
          {chapters.map((chapter, index) => (
            <li key={`${chapter.startMs}-${index}`}>
              <button
                type="button"
                onClick={() => jump(chapter.startMs)}
                title={chapter.summary || undefined}
                className={cn([
                  "flex w-full min-w-0 items-baseline gap-2 rounded px-1 py-0.5 text-left",
                  "hover:bg-muted/55 focus-visible:bg-muted/55 focus-visible:outline-none",
                ])}
              >
                <span className="text-muted-foreground shrink-0 text-xs tabular-nums">
                  {formatTimestamp(chapter.startMs)}
                </span>
                <span className="shrink-0 font-medium">{chapter.title}</span>
                {chapter.summary && (
                  <span className="text-muted-foreground min-w-0 truncate">
                    {chapter.summary}
                  </span>
                )}
              </button>
            </li>
          ))}
        </ol>
      )}
    </nav>
  );
}
