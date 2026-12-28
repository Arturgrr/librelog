import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";
import type { ReactNode } from "react";

import type { LocalApp } from "@anlg/plugin-library";
import { CaretDown } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { GlassDialogContent } from "~/shared/ui/glass-dialog";

/** The dictation apps Librelog can read where it runs. */
function localApps(): { app: LocalApp; name: string }[] {
  const os = platform();
  return [
    ...(os === "linux"
      ? []
      : [
          { app: "wisprFlow" as const, name: "Wispr Flow" },
          { app: "superwhisper" as const, name: "Superwhisper" },
        ]),
    ...(os === "macos" ? [{ app: "voiceInk" as const, name: "VoiceInk" }] : []),
    { app: "handy", name: "Handy" },
    { app: "openWhispr", name: "OpenWhispr" },
  ];
}

/** The apps to read from, behind one button. `children` are more places. */
export function ImportFromMenu({
  disabled,
  onChoose,
  children,
  ...labelProps
}: {
  "aria-describedby": string | undefined;
  disabled: boolean;
  onChoose: (app: LocalApp, name: string) => void;
  children?: ReactNode;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          {...labelProps}
          type="button"
          variant="outline"
          size="sm"
          className="w-full justify-center"
          disabled={disabled}
        >
          <Trans>Import from…</Trans>
          <CaretDown className="size-3.5" aria-hidden="true" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {localApps().map(({ app, name }) => (
          <DropdownMenuItem key={app} onSelect={() => onChoose(app, name)}>
            {name}
          </DropdownMenuItem>
        ))}
        {children}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function Outcome({
  error,
  done,
}: {
  error: Error | null;
  done: ReactNode;
}) {
  if (error) {
    return (
      <p role="alert" className="text-danger text-xs">
        {localizeExternalMessage(error.message)}
      </p>
    );
  }
  return done ? (
    <p role="status" className="text-muted-foreground text-xs">
      {done}
    </p>
  ) : null;
}

/** What was found and what of it would be added, before anything is. */
export function ConfirmDialog({
  open,
  title,
  lines,
  children,
  count,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  open: boolean;
  title: ReactNode;
  lines: ReactNode[];
  children?: ReactNode;
  count: number;
  busy: boolean;
  error: Error | null;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onCancel();
      }}
    >
      <GlassDialogContent className="max-w-[420px]">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription asChild>
            <div className="flex flex-col gap-1">
              {lines.map((line, index) => line && <p key={index}>{line}</p>)}
            </div>
          </DialogDescription>
        </DialogHeader>
        {children}
        {error && (
          <p role="alert" className="text-danger text-xs">
            {localizeExternalMessage(error.message)}
          </p>
        )}
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={onCancel}
          >
            <Trans>Cancel</Trans>
          </Button>
          <Button
            type="button"
            size="sm"
            disabled={busy || count === 0}
            onClick={onConfirm}
          >
            <Trans>Import {count}</Trans>
          </Button>
        </DialogFooter>
      </GlassDialogContent>
    </Dialog>
  );
}
