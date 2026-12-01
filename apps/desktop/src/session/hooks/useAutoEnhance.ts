import { t } from "@lingui/core/macro";
import { useEffect, useState } from "react";

import { toast } from "@anlg/ui/components/ui/toast";

import { getEnhancerService } from "~/services/enhancer";
import { type Tab, useTabs } from "~/store/zustand/tabs";

function showSummaryView(sessionId: string, noteId: string) {
  const tabsState = useTabs.getState();
  const sessionTab = tabsState.tabs.find(
    (candidate): candidate is Extract<Tab, { type: "sessions" }> =>
      candidate.type === "sessions" && candidate.id === sessionId,
  );
  if (sessionTab && sessionTab.state.view?.type !== "transcript") {
    tabsState.updateSessionTabState(sessionTab, {
      ...sessionTab.state,
      view: { type: "enhanced", id: noteId },
    });
  }
}

export function useAutoEnhance(tab: Extract<Tab, { type: "sessions" }>) {
  const sessionId = tab.id;
  const [skipReason, setSkipReason] = useState<string | null>(null);

  useEffect(() => {
    const service = getEnhancerService();
    if (!service) return;
    return service.on((event) => {
      if (event.sessionId !== sessionId) return;
      if (event.type === "auto-enhance-skipped") {
        setSkipReason(event.reason);
        if (event.reasonCode === "transcript_too_short") {
          toast.warning(t`Summary wasn't generated`, {
            id: `auto-summary-too-short-${sessionId}`,
            description: event.reason,
          });
        }
      }
      if (event.type === "auto-enhance-started") {
        showSummaryView(sessionId, event.noteId);
      }
      if (event.type === "auto-enhance-off") {
        toast.info(t`Transcript ready`, {
          id: `auto-summary-off-${sessionId}`,
          description: t`Automatic summaries are off.`,
          action: {
            label: t`Generate summary`,
            onClick: () => {
              void service
                .enhance(sessionId)
                .then((result) => {
                  if (result.type === "no_model") {
                    toast.error(t`Set up AI summaries first.`);
                  } else if (
                    result.type === "started" ||
                    result.type === "already_active"
                  ) {
                    showSummaryView(sessionId, result.noteId);
                  }
                })
                .catch((error: unknown) => {
                  console.error("[enhancer] manual summary failed", error);
                });
            },
          },
        });
      }
      if (event.type === "auto-enhance-no-model") {
        setSkipReason(t`No AI model configured`);
      }
    });
  }, [sessionId]);

  useEffect(() => {
    if (skipReason) {
      const timer = setTimeout(() => setSkipReason(null), 5000);
      return () => clearTimeout(timer);
    }
  }, [skipReason]);

  return { skipReason };
}
