import { useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import type { MouseEvent, ReactNode } from "react";

import { commands as transcriptionCommands } from "@anlg/plugin-transcription";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@anlg/ui/components/ui/tooltip";
import { cn } from "@anlg/utils";

import { formatCitationTime } from "./markers";

import { useSession } from "~/session/queries";
import { loadSensitiveSessionIds } from "~/session/sensitive";

export function CitationChip({
  label,
  ariaLabel,
  preview,
  onOpen,
}: {
  label: ReactNode;
  ariaLabel: string;
  preview: ReactNode;
  onOpen: () => void;
}) {
  const stop = (event: MouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
  };

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          contentEditable={false}
          aria-label={ariaLabel}
          onMouseDown={stop}
          onClick={(event) => {
            stop(event);
            onOpen();
          }}
          className={cn([
            "relative -top-px mx-0.5 inline-flex h-4 min-w-4 items-center justify-center gap-0.5 rounded px-1 align-middle",
            "bg-muted text-muted-foreground text-[10px] leading-none font-medium tabular-nums",
            "hover:bg-accent hover:text-foreground transition-colors",
          ])}
        >
          {label}
        </button>
      </TooltipTrigger>
      <TooltipContent side="top" className="max-w-[320px] whitespace-normal">
        {preview}
      </TooltipContent>
    </Tooltip>
  );
}

export function CitationPreview({
  title,
  time,
  excerpt,
}: {
  title: string;
  time: number | null;
  excerpt: string | null;
}) {
  return (
    <div className="flex flex-col gap-0.5 py-0.5">
      <span className="font-medium">
        {title}
        {time !== null && (
          <span className="ml-1.5 font-normal tabular-nums opacity-70">
            {formatCitationTime(time)}
          </span>
        )}
      </span>
      {excerpt && <span className="line-clamp-4 opacity-80">{excerpt}</span>}
    </div>
  );
}

/** Title and the transcript line at `ms` of a meeting the chat cited. */
export function MeetingCitationPreview({
  sessionId,
  ms,
}: {
  sessionId: string;
  ms: number | null;
}) {
  const { t } = useLingui();
  const session = useSession(sessionId);
  const excerpt = useQuery({
    queryKey: ["citation-excerpt", sessionId, ms],
    enabled: ms !== null,
    staleTime: 60_000,
    queryFn: async () => {
      if ((await loadSensitiveSessionIds()).has(sessionId)) return null;
      const result = await transcriptionCommands.renderSessionTranscript({
        session_id: sessionId,
        self_human_id: null,
      });
      if (result.status === "error" || !result.data || ms === null) {
        return null;
      }
      const segment = [...result.data.segments]
        .reverse()
        .find((candidate) => candidate.start_ms <= ms + 999);
      return segment ? `${segment.speaker_label}: ${segment.text}` : null;
    },
  });

  return (
    <CitationPreview
      title={session?.title?.trim() || t`Untitled`}
      time={ms}
      excerpt={excerpt.data ?? null}
    />
  );
}
