import type { ShortcutMode } from "@anlg/plugin-shortcut";

/** A shortcut let go of sooner than this was tapped, not held. */
const HELD_MS = 500;
/** How often the hint shows before it is taken as read. */
const MAX_HINTS = 3;

/**
 * Whether a dictation that heard nothing ended because its shortcut was only
 * tapped where it must be held. `heldMs` is null for one that something else
 * ended, or that a double tap locked.
 */
export function wantsHoldHint({
  mode,
  heldMs,
  shown,
}: {
  mode: ShortcutMode;
  heldMs: number | null;
  shown: number;
}) {
  return (
    (mode === "hold" || mode === "holdOrDoubleTap") &&
    heldMs !== null &&
    heldMs < HELD_MS &&
    shown < MAX_HINTS
  );
}
