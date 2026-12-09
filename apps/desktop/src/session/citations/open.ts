import { jumpTranscriptTo } from "~/session/chapters/jump";
import { useTabs } from "~/store/zustand/tabs";

/**
 * Opens a meeting on its transcript at `ms`, or on the user's own note for a
 * note source. Without a time it only opens the meeting.
 */
export function openCitedSource(
  sessionId: string,
  target: { ms: number | null } | { note: true },
) {
  const tabs = useTabs.getState();
  tabs.openNew({ type: "sessions", id: sessionId });

  const opened = useTabs
    .getState()
    .tabs.find((tab) => tab.type === "sessions" && tab.id === sessionId);
  if (opened?.type !== "sessions") return;

  if ("note" in target) {
    tabs.updateSessionTabState(opened, {
      ...opened.state,
      view: { type: "raw" },
    });
    return;
  }
  if (target.ms === null) return;

  tabs.updateSessionTabState(opened, {
    ...opened.state,
    view: { type: "transcript" },
  });
  jumpTranscriptTo(sessionId, target.ms);
}
