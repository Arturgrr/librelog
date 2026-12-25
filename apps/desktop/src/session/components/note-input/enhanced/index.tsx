import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import type { EditorView } from "prosemirror-view";
import { forwardRef, type ReactNode } from "react";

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
import {
  acknowledgeTranscriptChange,
  dismissFallbackModel,
} from "~/services/enhancer/generation-record";
import { hasStoredNoteContent } from "~/session/components/shared";
import { shouldShowEmptySummaryConfigError } from "~/session/enhance-config";
import { useEnhancedNote } from "~/session/queries";
import { useIsShortMeeting } from "~/session/queries/short-meeting";
import { useShownSummaryEdit } from "~/session/summary-edits";
import { SummaryEditNotice } from "~/session/summary-edits/notice";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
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
    const llmStatus = useLLMConnectionStatus();
    const { status, error, streamedText } = useAITaskTask(taskId, "enhance");
    const enhancedNote = useEnhancedNote(enhancedNoteId);
    const content = enhancedNote?.content;
    const edit = useShownSummaryEdit(enhancedNoteId);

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
          <ConfigError />
        ) : (
          <EmptySummary sessionId={sessionId} />
        )
      ) : null;
    }

    if (status === "idle" && isConfigError && !hasContent) {
      return <ConfigError />;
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
        {!hasContent && <ShortMeetingNotice sessionId={sessionId} />}
        <SummaryNotices sessionId={sessionId} enhancedNoteId={enhancedNoteId} />
        {edit && <SummaryEditNotice editId={edit.id} />}
        <EnhancedEditor
          ref={ref}
          sessionId={sessionId}
          sessionTitle={sessionTitle}
          enhancedNoteId={enhancedNoteId}
          content={enhancedNote.content}
          change={edit}
          onNavigateToTitle={onNavigateToTitle}
          onViewReady={onViewReady}
          onViewDisposed={onViewDisposed}
        />
      </>
    );
  },
);

function SummaryNotices({
  sessionId,
  enhancedNoteId,
}: {
  sessionId: string;
  enhancedNoteId: string;
}) {
  const { transcriptChanged, fallbackModel, isGenerating, regenerate, dialog } =
    useRegenerateSummary({ sessionId, enhancedNoteId });
  const { t } = useLingui();
  const model = fallbackModel ? displayLlmModelId(fallbackModel) : "";

  return (
    <>
      {fallbackModel && !isGenerating && (
        <SummaryBanner
          keepLabel={t`Dismiss`}
          onRegenerate={regenerate}
          onKeep={() => dismissFallbackModel(sessionId, enhancedNoteId)}
        >
          <Trans>
            Written with {model}, your fallback model, because the summary model
            failed.
          </Trans>
        </SummaryBanner>
      )}
      {transcriptChanged && !isGenerating && (
        <SummaryBanner
          keepLabel={t`Keep this summary`}
          onRegenerate={regenerate}
          onKeep={() => acknowledgeTranscriptChange(sessionId, enhancedNoteId)}
        >
          <Trans>The transcript changed after this summary was written.</Trans>
        </SummaryBanner>
      )}
      {dialog}
    </>
  );
}

function SummaryBanner({
  children,
  keepLabel,
  onRegenerate,
  onKeep,
}: {
  children: ReactNode;
  keepLabel: string;
  onRegenerate: () => void;
  onKeep: () => Promise<void>;
}) {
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
      <span className="min-w-0 flex-1">{children}</span>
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
        aria-label={keepLabel}
        title={keepLabel}
        disabled={keep.isPending}
        onClick={() => keep.mutate()}
        className="hover:bg-hover hover:text-foreground rounded-xs p-1"
      >
        <X className="size-3" />
      </button>
    </div>
  );
}

function useGenerateSummary(sessionId: string, { short }: { short: boolean }) {
  const { t } = useLingui();
  return useMutation({
    mutationFn: async () => {
      if (!isMainAITaskHostWindow()) {
        await requestMainEnhance(sessionId, short ? { short } : undefined);
        return;
      }
      const service = getEnhancerService();
      if (!service) throw new Error(t`Summary generation is not ready yet.`);
      const result = await service.enhance(
        sessionId,
        short ? { short } : undefined,
      );
      if (result.type === "no_model")
        throw new Error(t`Set up AI summaries first.`);
      if (result.type === "too_short")
        throw new Error(t`Not enough transcript recorded to summarize.`);
    },
  });
}

function ShortMeetingNotice({ sessionId }: { sessionId: string }) {
  return useIsShortMeeting(sessionId) ? (
    <ShortMeetingBanner sessionId={sessionId} />
  ) : null;
}

function ShortMeetingBanner({ sessionId }: { sessionId: string }) {
  const generate = useGenerateSummary(sessionId, { short: true });
  return (
    <div
      role="status"
      className="text-muted-foreground mb-2 flex items-center gap-2 text-xs"
    >
      <span className="min-w-0 flex-1">
        {generate.error ? (
          generate.error.message
        ) : (
          <Trans>This meeting is too short for the automatic summary.</Trans>
        )}
      </span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="h-6 px-2 text-xs"
        disabled={generate.isPending}
        onClick={() => generate.mutate()}
      >
        <Trans>Summarize anyway</Trans>
      </Button>
    </div>
  );
}

function EmptySummary({ sessionId }: { sessionId: string }) {
  const short = useIsShortMeeting(sessionId);
  const generate = useGenerateSummary(sessionId, { short });
  return (
    <div className="flex h-full flex-col items-center justify-center gap-4 px-6">
      {short && (
        <p className="text-muted-foreground max-w-md text-center text-sm">
          <Trans>This meeting is too short for the automatic summary.</Trans>
        </p>
      )}
      <Button onClick={() => generate.mutate()} disabled={generate.isPending}>
        {short ? (
          <Trans>Summarize anyway</Trans>
        ) : (
          <Trans>Generate summary</Trans>
        )}
      </Button>
      {generate.error && <p role="alert">{generate.error.message}</p>}
    </div>
  );
}
