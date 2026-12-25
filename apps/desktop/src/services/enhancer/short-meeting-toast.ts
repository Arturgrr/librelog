import { t } from "@lingui/core/macro";

import { toast } from "@anlg/ui/components/ui/toast";

/** Says a meeting is too short, and offers a brief summary when it has words. */
export function showShortMeetingToast({
  sessionId,
  wordCount,
  onSummarize,
}: {
  sessionId: string;
  wordCount: number;
  onSummarize: () => void;
}) {
  toast.info(t`This meeting is short`, {
    id: `auto-summary-too-short-${sessionId}`,
    description:
      wordCount > 0
        ? t`Too little was said for the automatic summary.`
        : t`No words were recorded, so there is nothing to summarize.`,
    ...(wordCount > 0
      ? { action: { label: t`Summarize anyway`, onClick: onSummarize } }
      : {}),
  });
}
