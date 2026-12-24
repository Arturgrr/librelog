import { useLingui } from "@lingui/react/macro";

import { cn } from "@anlg/utils";

import { runs, useScreenHistoryStatus } from "./state";

/**
 * Says in the main window that the screen memory or the replay runs, for
 * desktops without a tray.
 */
export function ScreenHistoryIndicator({ of }: { of: "memory" | "replay" }) {
  const { t } = useLingui();
  const phase = useScreenHistoryStatus((state) => state.status?.[of].phase);
  if (!runs(phase)) return null;
  const holding = phase === "held";
  const label =
    of === "memory"
      ? holding
        ? t`Screen memory is paused`
        : t`Screen memory is on`
      : holding
        ? t`Replay is paused`
        : t`Replay is on`;
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      className={cn([
        "mr-1 size-2 shrink-0 rounded-full",
        holding ? "border-icon-muted border" : "bg-destructive",
      ])}
    />
  );
}
