import type { HudAppearance, HudPosition } from "@anlg/plugin-dictation";

import { useConfigValue } from "~/shared/config";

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

export const HUD_SCALES = [80, 100, 125] as const;
export const HUD_OPACITY = { min: 30, max: 100 } as const;

/**
 * The indicator's look from its settings, or null for its usual one: a size
 * offered, an opacity within range, the colour as 0xRRGGBB when it is a
 * "#rrggbb" one, and stillness.
 */
export function hudAppearance({
  scale,
  opacity,
  color,
  reduceMotion,
}: {
  scale: number;
  opacity: number;
  color: string;
  reduceMotion: boolean;
}): HudAppearance | null {
  const size = HUD_SCALES.find((offered) => offered === scale) ?? 100;
  const alpha = Number.isFinite(opacity)
    ? Math.round(Math.min(Math.max(opacity, HUD_OPACITY.min), HUD_OPACITY.max))
    : HUD_OPACITY.max;
  const rgb = /^#[0-9a-f]{6}$/iu.test(color)
    ? Number.parseInt(color.slice(1), 16)
    : null;
  if (size === 100 && alpha === 100 && rgb === null && !reduceMotion)
    return null;
  return { scale: size, opacity: alpha, color: rgb, reduceMotion };
}

export function useHudAppearance(): HudAppearance | null {
  return hudAppearance({
    scale: useConfigValue("dictation_hud_scale"),
    opacity: useConfigValue("dictation_hud_opacity"),
    color: useConfigValue("dictation_hud_color"),
    reduceMotion: useConfigValue("dictation_hud_reduce_motion"),
  });
}
