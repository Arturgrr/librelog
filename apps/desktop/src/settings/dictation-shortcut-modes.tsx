import { Trans, useLingui } from "@lingui/react/macro";
import { motion, useReducedMotion } from "motion/react";
import { useState } from "react";

import type { ShortcutMode } from "@anlg/plugin-shortcut";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { cn } from "@anlg/utils";

import { SHORTCUT_MODES } from "~/dictation/shortcut-modes";

/** Each mode's name and what it does, in Hex's words. */
function useModeCopy() {
  const { t } = useLingui();
  return {
    holdOrDoubleTap: {
      name: t`Hold or double-tap`,
      caption: t`Hold to talk, or double-tap to talk hands-free`,
    },
    hold: { name: t`Hold`, caption: t`Hold to talk, let go to finish` },
    tap: {
      name: t`Tap`,
      caption: t`Tap to talk hands-free, tap again to finish`,
    },
    doubleTap: {
      name: t`Double tap`,
      caption: t`Double-tap to talk hands-free, tap again to finish`,
    },
  } satisfies Record<ShortcutMode, { name: string; caption: string }>;
}

export function ShortcutModeSelect({
  label,
  value,
  disabled,
  onChange,
}: {
  label: string;
  value: ShortcutMode;
  disabled: boolean;
  onChange: (mode: ShortcutMode) => void;
}) {
  const copy = useModeCopy();
  return (
    <Select
      value={value}
      disabled={disabled}
      onValueChange={(next) => onChange(next as ShortcutMode)}
    >
      <SelectTrigger aria-label={label} className="h-9 w-40 text-xs">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {SHORTCUT_MODES.map((mode) => (
          <SelectItem key={mode} value={mode}>
            {copy[mode].name}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

// Each mode's take on a 0–100 tape: when the key is down, and when it
// records. From the scripts of Hex's `src/rune_ui/explainer.rs`.
const SCRIPTS: Record<
  ShortcutMode,
  { key: [number, number][]; recording: [number, number][] }
> = {
  holdOrDoubleTap: {
    key: [
      [6, 34],
      [48, 52],
      [56, 60],
      [88, 92],
    ],
    recording: [
      [6, 34],
      [48, 52],
      [56, 88],
    ],
  },
  hold: { key: [[10, 70]], recording: [[10, 70]] },
  tap: {
    key: [
      [10, 14],
      [72, 76],
    ],
    recording: [[10, 72]],
  },
  doubleTap: {
    key: [
      [10, 14],
      [20, 24],
      [78, 82],
    ],
    recording: [[20, 78]],
  },
};

const TAKE_SECONDS = 4;

function Tape({ mode }: { mode: ShortcutMode }) {
  const reduced = useReducedMotion();
  const script = SCRIPTS[mode];
  const lane = (spans: [number, number][], className: string) => (
    <div className="bg-muted relative h-2 overflow-hidden rounded-full">
      {spans.map(([from, to]) => (
        <span
          key={from}
          className={cn(["absolute inset-y-0 rounded-full", className])}
          style={{ left: `${from}%`, width: `${to - from}%` }}
        />
      ))}
    </div>
  );
  return (
    <div aria-hidden="true" className="relative flex flex-col gap-1.5">
      {lane(script.key, "bg-foreground/70")}
      {lane(script.recording, "bg-destructive")}
      {!reduced && (
        <motion.span
          className="bg-ring absolute -inset-y-1 w-px"
          initial={{ left: "0%" }}
          animate={{ left: "100%" }}
          transition={{
            duration: TAKE_SECONDS,
            ease: "linear",
            repeat: Infinity,
          }}
        />
      )}
    </div>
  );
}

/** Opens a dialog showing how each mode starts and stops a dictation. */
export function ShortcutModeExplainer() {
  const [open, setOpen] = useState(false);
  const copy = useModeCopy();
  return (
    <>
      <Button
        type="button"
        size="sm"
        variant="ghost"
        onClick={() => setOpen(true)}
      >
        <Trans>How modes work</Trans>
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>
              <Trans>Shortcut modes</Trans>
            </DialogTitle>
            <DialogDescription>
              <Trans>
                The top line is the key, the bottom one is the recording.
              </Trans>
            </DialogDescription>
          </DialogHeader>
          <ul className="flex flex-col gap-4">
            {SHORTCUT_MODES.map((mode) => (
              <li key={mode} className="flex flex-col gap-2">
                <div>
                  <p className="text-sm font-medium">{copy[mode].name}</p>
                  <p className="text-muted-foreground text-xs">
                    {copy[mode].caption}
                  </p>
                </div>
                <Tape mode={mode} />
              </li>
            ))}
          </ul>
        </DialogContent>
      </Dialog>
    </>
  );
}
