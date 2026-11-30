import type { HudPosition } from "@anlg/plugin-dictation";

const HUD_POSITIONS = ["top", "bottom", "hidden", "notch"] as const;

/** The notch indicator is drawn by the macOS HUD alone. */
export function hudPositions(os: string): readonly HudPosition[] {
  return os === "macos"
    ? HUD_POSITIONS
    : HUD_POSITIONS.filter((position) => position !== "notch");
}

export function normalizeHudPosition(value: string, os: string): HudPosition {
  return hudPositions(os).find((position) => position === value) ?? "top";
}

/** Points between the HUD and the Dock or taskbar at the bottom, as Hex's. */
export const HUD_BOTTOM_GAP = { default: 24, max: 400 } as const;

export function normalizeHudBottomGap(value: number): number {
  return Number.isFinite(value)
    ? Math.round(Math.min(Math.max(value, 0), HUD_BOTTOM_GAP.max))
    : HUD_BOTTOM_GAP.default;
}

/**
 * Annotate's capsule sits at the top of the screen from the start of a
 * recording until its annotation is ready: a HUD there shows at the bottom
 * edge meanwhile, clear of it, as in Hex.
 */
export function hudPositionBesideAnnotate(
  position: HudPosition,
  annotating: boolean,
): HudPosition {
  return annotating && (position === "top" || position === "notch")
    ? "bottom"
    : position;
}
