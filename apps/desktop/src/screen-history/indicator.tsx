import { useLingui } from "@lingui/react/macro";

import { runs, useScreenHistoryStatus } from "./state";

import { LeftSurfaceChromeButton } from "~/main/sidebar-timeline-chrome";
import { useTabs } from "~/store/zustand/tabs";

/**
 * Says in the main window that the screen memory or the replay runs, for
 * desktops without a tray; opens its settings.
 */
export function ScreenHistoryIndicator() {
  const { t } = useLingui();
  const status = useScreenHistoryStatus((state) => state.status);
  const openNew = useTabs((state) => state.openNew);
  const memory = runs(status?.memory.phase);
  const replay = runs(status?.replay.phase);
  if (!memory && !replay) return null;
  const holding = memory
    ? status?.memory.phase === "held"
    : status?.replay.phase === "held";
  const label = memory
    ? holding
      ? t`Screen memory is paused`
      : t`Screen memory is on`
    : holding
      ? t`Replay is paused`
      : t`Replay is on`;
  return (
    <LeftSurfaceChromeButton
      ariaLabel={label}
      onClick={() =>
        openNew({
          type: "settings",
          state: { tab: memory ? "screen-memory" : "annotate" },
        })
      }
    >
      <span
        title={label}
        className={
          holding
            ? "border-icon-muted size-2 rounded-full border"
            : "bg-destructive size-2 rounded-full"
        }
      />
    </LeftSurfaceChromeButton>
  );
}
