import { Trans, useLingui } from "@lingui/react/macro";

import { ArrowsClockwise, WarningCircle } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { useAITask } from "~/ai/contexts";
import { useLanguageModel, useSummaryFallbackModel } from "~/ai/hooks";
import {
  isMainAITaskHostWindow,
  requestMainEnhance,
} from "~/ai/task-window-sync";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useEnhancedNote } from "~/session/queries";
import { useIsShortMeeting } from "~/session/queries/short-meeting";
import { getAIErrorSource } from "~/store/zustand/ai-task/shared/error-source";
import { createTaskId } from "~/store/zustand/ai-task/task-configs";

export function EnhanceError({
  sessionId,
  enhancedNoteId,
  error,
}: {
  sessionId: string;
  enhancedNoteId: string;
  error: Error | undefined;
}) {
  const model = useLanguageModel();
  const fallback = useSummaryFallbackModel();
  const brief = useIsShortMeeting(sessionId);
  const generate = useAITask((state) => state.generate);
  const note = useEnhancedNote(enhancedNoteId);
  const templateId = note?.templateId || undefined;

  const handleRetry = () => {
    if (!model) return;

    if (!isMainAITaskHostWindow()) {
      void requestMainEnhance(sessionId, {
        // Without one, the main window would pick the default template.
        templateId: note ? (templateId ?? null) : undefined,
        targetNoteId: note ? enhancedNoteId : undefined,
        ...(brief ? { short: true } : {}),
      });
      return;
    }

    const taskId = createTaskId(enhancedNoteId, "enhance");
    void generate(taskId, {
      model,
      fallback,
      taskType: "enhance",
      args: {
        sessionId,
        enhancedNoteId,
        templateId,
        ...(brief ? { brief } : {}),
      },
    });
  };

  return (
    <div
      role="alert"
      className="flex h-full min-h-[400px] flex-col items-center justify-center px-6 text-center"
    >
      <WarningCircle
        aria-hidden
        className="text-muted-foreground mb-5 size-9 stroke-[1.5]"
      />
      <div className="mb-6 flex max-w-md flex-col gap-2">
        <p className="text-base font-medium">
          <Trans>Summary generation failed</Trans>
        </p>
        <p className="text-muted-foreground text-sm leading-relaxed">
          {(error?.message && localizeExternalMessage(error.message)) || (
            <Trans>Something went wrong while generating the summary.</Trans>
          )}
        </p>
        <ErrorSourceNote error={error} />
      </div>
      <Button
        onClick={handleRetry}
        disabled={!model}
        size="sm"
        className="gap-2"
        variant="default"
      >
        <ArrowsClockwise size={16} />
        <span>
          <Trans>Retry</Trans>
        </span>
      </Button>
    </div>
  );
}

function ErrorSourceNote({ error }: { error: Error | undefined }) {
  const { t } = useLingui();
  const source = getAIErrorSource(error);
  if (!source) {
    return null;
  }

  let label: string;
  switch (source.kind) {
    case "provider": {
      const provider = source.provider;
      label = provider
        ? t`Source: ${provider} (AI model provider)`
        : t`Source: AI model provider`;
      break;
    }
    case "openrouter":
      label = t`Source: OpenRouter (AI routing service)`;
      break;
    case "upstream":
      label = t`Source: OpenRouter or the AI model provider`;
      break;
  }

  return <p className="text-muted-foreground text-xs">{label}</p>;
}
