import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import type { EditorView } from "prosemirror-view";
import { forwardRef } from "react";

import type { NoteEditorRef } from "@anlg/editor/note";
import { ArrowClockwise, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { defaultSummaryDocumentId } from "@anlg/utils/session";

import { useRegenerateSummary } from "../regenerate-summary";
import { ConfigError } from "./config-error";
import { EnhancedEditor } from "./editor";
import { EnhanceError } from "./enhance-error";
import { StreamingView } from "./streaming";

import { useAITaskTask } from "~/ai/hooks";
import { useLLMConnectionStatus } from "~/ai/hooks";
import {
  isMainAITaskHostWindow,
  requestMainEnhance,
} from "~/ai/task-window-sync";
import { getEnhancerService } from "~/services/enhancer";
import { acknowledgeTranscriptChange } from "~/services/enhancer/generation-record";
import { hasStoredNoteContent } from "~/session/components/shared";
import { shouldShowEmptySummaryConfigError } from "~/session/enhance-config";
import { useEnhancedNote } from "~/session/queries";
import { createTaskId } from "~/store/zustand/ai-task/task-configs";

export const Enhanced = forwardRef<
  NoteEditorRef,
  {
    sessionId: string;
    sessionTitle: string;
    enhancedNoteId: string;
    onNavigateToTitle?: (pixelWidth?: number) => void;
    onViewReady?: (view: EditorView) => void;
    onViewDisposed?: (view: EditorView) => void;
  }
>(
  (
    {
      sessionId,
      sessionTitle,
      enhancedNoteId,
      onNavigateToTitle,
      onViewReady,
      onViewDisposed,
    },
    ref,
  ) => {
    const taskId = createTaskId(enhancedNoteId, "enhance");
    const llmStatus = useLLMConnectionStatus(sessionId);
    const { status, error, streamedText } = useAITaskTask(taskId, "enhance");
    const enhancedNote = useEnhancedNote(enhancedNoteId);
    const content = enhancedNote?.content;

    const hasContent = hasStoredNoteContent(content);
    const isAwaitingPersistedContent =
      status === "success" && streamedText.trim().length > 0 && !hasContent;
    const showStreaming = status === "generating" || isAwaitingPersistedContent;
    const isConfigError = shouldShowEmptySummaryConfigError(llmStatus);

    if (status === "error") {
      return (
        <EnhanceError
          sessionId={sessionId}
          enhancedNoteId={enhancedNoteId}
          error={error}
        />
      );
    }

    if (!enhancedNote) {
      return showStreaming ? (
        <StreamingView
          sessionId={sessionId}
          sessionTitle={sessionTitle}
          enhancedNoteId={enhancedNoteId}
        />
      ) : enhancedNoteId === defaultSummaryDocumentId(sessionId) ? (
        isConfigError ? (
          <ConfigError status={llmStatus} />
        ) : (
          <EmptySummary sessionId={sessionId} />
        )
      ) : null;
    }

    if (status === "idle" && isConfigError && !hasContent) {
      return <ConfigError status={llmStatus} />;
    }

    if (showStreaming) {
      return (
        <StreamingView
          sessionId={sessionId}
          sessionTitle={sessionTitle}
          enhancedNoteId={enhancedNoteId}
        />
      );
    }

    return (
      <>
        <TranscriptChangedNotice
          sessionId={sessionId}
          enhancedNoteId={enhancedNoteId}
        />
        <EnhancedEditor
          ref={ref}
          sessionId={sessionId}
          sessionTitle={sessionTitle}
          enhancedNoteId={enhancedNoteId}
          content={enhancedNote.content}
          onNavigateToTitle={onNavigateToTitle}
          onViewReady={onViewReady}
          onViewDisposed={onViewDisposed}
        />
      </>
    );
  },
);

function TranscriptChangedNotice({
  sessionId,
  enhancedNoteId,
}: {
  sessionId: string;
  enhancedNoteId: string;
}) {
  const { transcriptChanged, isGenerating, regenerate, dialog } =
    useRegenerateSummary({ sessionId, enhancedNoteId });

  return (
    <>
      {transcriptChanged && !isGenerating && (
        <TranscriptChangedBanner
          onRegenerate={regenerate}
          onKeep={() => acknowledgeTranscriptChange(sessionId, enhancedNoteId)}
        />
      )}
      {dialog}
    </>
  );
}

function TranscriptChangedBanner({
  onRegenerate,
  onKeep,
}: {
  onRegenerate: () => void;
  onKeep: () => Promise<void>;
}) {
  const { t } = useLingui();
  const keep = useMutation({
    mutationFn: onKeep,
    onError: (error) => {
      console.error("[enhanced] failed to keep the summary", error);
    },
  });

  return (
    <div
      role="status"
      className="text-muted-foreground mb-2 flex items-center gap-2 text-xs"
    >
      <span className="min-w-0 flex-1">
        <Trans>The transcript changed after this summary was written.</Trans>
      </span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="h-6 gap-1 px-2 text-xs"
        onClick={onRegenerate}
      >
        <ArrowClockwise className="size-3" />
        <Trans>Regenerate</Trans>
      </Button>
      <button
        type="button"
        aria-label={t`Keep this summary`}
        title={t`Keep this summary`}
        disabled={keep.isPending}
        onClick={() => keep.mutate()}
        className="hover:bg-hover hover:text-foreground rounded-xs p-1"
      >
        <X className="size-3" />
      </button>
    </div>
  );
}

function EmptySummary({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const generate = useMutation({
    mutationFn: async () => {
      if (!isMainAITaskHostWindow()) {
        await requestMainEnhance(sessionId);
        return;
      }
      const service = getEnhancerService();
      if (!service) throw new Error(t`Summary generation is not ready yet.`);
      const result = await service.enhance(sessionId);
      if (result.type === "no_model")
        throw new Error(t`Set up AI summaries first.`);
      if (result.type === "too_short")
        throw new Error(t`Not enough transcript recorded to summarize.`);
    },
  });
  return (
    <div className="flex h-full flex-col items-center justify-center gap-4 px-6">
      <Button onClick={() => generate.mutate()} disabled={generate.isPending}>
        <Trans>Generate summary</Trans>
      </Button>
      {generate.error && <p role="alert">{generate.error.message}</p>}
    </div>
  );
}
