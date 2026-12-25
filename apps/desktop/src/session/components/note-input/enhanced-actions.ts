import { t } from "@lingui/core/macro";
import { useCallback, useRef } from "react";

import { toast } from "@anlg/ui/components/ui/toast";

import {
  useAITaskTask,
  useLanguageModel,
  useLanguageModelFactory,
  useSummaryFallbackModel,
} from "~/ai/hooks";
import {
  isMainAITaskHostWindow,
  requestMainAITaskCancel,
  requestMainEnhance,
} from "~/ai/task-window-sync";
import { getEnhancerService, type LlmChoice } from "~/services/enhancer";
import { getEligibility } from "~/services/enhancer/eligibility";
import { showShortMeetingToast } from "~/services/enhancer/short-meeting-toast";
import { loadSessionContentSnapshot } from "~/session/content-queries";
import { useEnhancedNote } from "~/session/queries";
import { createTaskId } from "~/store/zustand/ai-task/task-configs";

export function useEnhancedNoteActions({
  enhancedNoteId,
  sessionId,
}: {
  enhancedNoteId: string | null;
  sessionId: string;
}) {
  const configuredModel = useLanguageModel();
  const modelFor = useLanguageModelFactory();
  const fallback = useSummaryFallbackModel();
  const taskId = enhancedNoteId
    ? createTaskId(enhancedNoteId, "enhance")
    : null;

  const note = useEnhancedNote(enhancedNoteId ?? "");
  const noteTemplateId = note?.templateId || undefined;

  const enhanceTask = useAITaskTask(taskId, "enhance");

  const onRegenerateRef = useRef<
    (
      templateId: string | null,
      options?: { instruction?: string; model?: LlmChoice; short?: boolean },
    ) => Promise<void>
  >(async () => {});
  const onRegenerate = useCallback(
    async (
      templateId: string | null,
      options: {
        instruction?: string;
        model?: LlmChoice;
        short?: boolean;
      } = {},
    ) => {
      if (!enhancedNoteId) {
        return;
      }

      const model = options.model ? modelFor(options.model) : configuredModel;
      if (!model) {
        toast.error(
          t`Set up Intelligence in Settings before regenerating this summary.`,
        );
        return;
      }

      const snapshot = await loadSessionContentSnapshot(sessionId);
      let brief = false;
      if (snapshot) {
        const eligibility = getEligibility(snapshot.transcripts);
        if (
          !eligibility.eligible &&
          eligibility.code === "transcript_too_short"
        ) {
          if (!options.short || eligibility.wordCount === 0) {
            showShortMeetingToast({
              sessionId,
              wordCount: eligibility.wordCount,
              onSummarize: () =>
                void onRegenerateRef.current(templateId, {
                  ...options,
                  short: true,
                }),
            });
            return;
          }
          brief = true;
        }
      }

      if (!isMainAITaskHostWindow()) {
        void requestMainEnhance(sessionId, {
          templateId: templateId ?? noteTemplateId,
          targetNoteId: note ? enhancedNoteId : undefined,
          ...options,
        });
        return;
      }

      if (!note) {
        await getEnhancerService()?.enhance(sessionId, {
          templateId: templateId ?? noteTemplateId,
          ...options,
        });
        return;
      }

      await enhanceTask.start({
        model,
        fallback,
        args: {
          sessionId,
          enhancedNoteId,
          templateId: templateId ?? noteTemplateId,
          ...(options.instruction?.trim()
            ? { instruction: options.instruction.trim() }
            : {}),
          ...(brief ? { brief } : {}),
        },
      });
    },
    [
      enhancedNoteId,
      configuredModel,
      modelFor,
      fallback,
      enhanceTask.start,
      sessionId,
      noteTemplateId,
      note,
    ],
  );

  onRegenerateRef.current = onRegenerate;

  const onCancel = useCallback(() => {
    if (!taskId) {
      return;
    }

    if (!isMainAITaskHostWindow()) {
      void requestMainAITaskCancel(taskId);
      return;
    }

    enhanceTask.cancel();
  }, [enhanceTask.cancel, taskId]);

  return {
    isGenerating: enhanceTask.isGenerating,
    isError: enhanceTask.isError,
    error: enhanceTask.error,
    onRegenerate,
    onCancel,
  };
}
