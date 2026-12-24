import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";

import { pauseScreenMemory } from "./lifecycle";
import { useScreenHistoryStatus } from "./state";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { HistoryBlocked, HoldReason } from "~/settings/replay";

/** Whether the screen memory is running, and the button that pauses it. */
export function MemoryState() {
  const status = useScreenHistoryStatus((state) => state.status?.memory);
  const pause = useMutation({ mutationFn: pauseScreenMemory });
  const off = !status || status.phase === "off";
  return (
    <div className="flex items-center justify-between gap-4">
      <p className="text-muted-foreground text-xs" role="status">
        {off ? (
          <HistoryBlocked />
        ) : status.phase === "on" ? (
          <Trans>On. Librelog's menu shows it while it runs.</Trans>
        ) : status.phase === "held" && status.hold ? (
          <HoldReason hold={status.hold} />
        ) : (
          <span className="text-destructive">
            {localizeExternalMessage(status.error ?? "")}
          </span>
        )}
      </p>
      {!off && status.phase !== "failed" && (
        <Button
          variant="outline"
          size="sm"
          disabled={pause.isPending}
          onClick={() => pause.mutate(!status.paused)}
        >
          {status.paused ? <Trans>Resume</Trans> : <Trans>Pause</Trans>}
        </Button>
      )}
    </div>
  );
}
