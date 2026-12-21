import { Trans, useLingui } from "@lingui/react/macro";

import { AppWindow } from "@anlg/ui/components/icons";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { DropdownMenuItem } from "@anlg/ui/components/ui/dropdown-menu";

import { summarizeAppLog, useSessionAppLog } from "~/session/queries/app-log";

/** Shown only for meetings that recorded with the app log on. */
export function AppLogMenuItem({
  sessionId,
  onOpen,
}: {
  sessionId: string;
  onOpen: () => void;
}) {
  const rows = useSessionAppLog(sessionId);
  if (rows.length === 0) return null;
  return (
    <DropdownMenuItem onClick={onOpen} className="cursor-pointer">
      <AppWindow />
      <span>
        <Trans>Apps used…</Trans>
      </span>
    </DropdownMenuItem>
  );
}

function formatDuration(ms: number) {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 1) return `${Math.max(1, Math.round(ms / 1000))}s`;
  if (minutes < 60) return `${minutes}m`;
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

export function AppLogDialog({
  sessionId,
  open,
  onOpenChange,
}: {
  sessionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { i18n } = useLingui();
  const rows = useSessionAppLog(sessionId);
  const totals = summarizeAppLog(rows);
  const time = (iso: string) =>
    new Date(iso).toLocaleTimeString(i18n.locale, {
      hour: "2-digit",
      minute: "2-digit",
    });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[70vh] max-w-md overflow-y-auto">
        <DialogHeader className="gap-1 text-left sm:text-left">
          <DialogTitle className="text-[13px] font-semibold">
            <Trans>Apps used during the meeting</Trans>
          </DialogTitle>
          <DialogDescription className="text-xs">
            <Trans>The app in front while the meeting recorded.</Trans>
          </DialogDescription>
        </DialogHeader>
        <ul className="flex flex-col gap-1 text-xs">
          {totals.map((total) => (
            <li key={total.app_name} className="flex justify-between gap-2">
              <span className="truncate font-medium">{total.app_name}</span>
              <span className="text-muted-foreground tabular-nums">
                {formatDuration(total.ms)}
              </span>
            </li>
          ))}
        </ul>
        <ol className="border-border flex flex-col gap-0.5 border-t pt-2 text-xs">
          {rows.map((row) => (
            <li key={row.started_at} className="flex gap-2">
              <span className="text-muted-foreground tabular-nums">
                {time(row.started_at)}–{time(row.ended_at)}
              </span>
              <span className="truncate">
                {row.app_name}
                {row.window_title ? ` — ${row.window_title}` : ""}
              </span>
            </li>
          ))}
        </ol>
      </DialogContent>
    </Dialog>
  );
}
