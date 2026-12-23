import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { commands as libraryCommands } from "@anlg/plugin-library";
import { Button } from "@anlg/ui/components/ui/button";

/** How far a backup, restore or import is, with a way to stop it. */
export function JobProgress({
  label,
  done,
  total,
}: {
  label: string;
  done: number;
  total: number;
}) {
  const stop = useMutation({ mutationFn: () => libraryCommands.stop() });
  const percent = total > 0 ? Math.min(100, (done / total) * 100) : 0;

  return (
    <div className="flex items-center gap-3">
      <div className="min-w-0 flex-1">
        <p className="text-muted-foreground mb-1 text-xs">{label}</p>
        <div
          role="progressbar"
          aria-label={label}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(percent)}
          className="bg-layer-2 h-1 overflow-hidden rounded-full"
        >
          <div
            className="bg-foreground h-full transition-[width] duration-300"
            style={{ width: `${percent}%` }}
          />
        </div>
      </div>
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={stop.isPending || stop.isSuccess}
        onClick={() => stop.mutate()}
      >
        {stop.isSuccess ? <Trans>Stopping…</Trans> : <Trans>Stop</Trans>}
      </Button>
    </div>
  );
}
