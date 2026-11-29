import type { SoundSet } from "@anlg/plugin-sfx";

import { SETTING_DEFINITIONS } from "~/settings/schema";

/** In the order Settings lists them, Librelog's own first. */
export const SOUND_SETS = [
  "librelog",
  "classic",
  "kalimba",
  "click",
  "soft",
  "wood",
  "analog",
] as const satisfies readonly SoundSet[];

/** A stored set this version doesn't have plays Librelog's own. */
export function normalizeSoundSet(value: string): SoundSet {
  return SOUND_SETS.find((set) => set === value) ?? "librelog";
}

/** The level each sound plays at, a fraction of its own, from a percent. */
export function soundLevel(percent: number): number {
  const value = Number.isFinite(percent)
    ? percent
    : SETTING_DEFINITIONS.dictation_sound_volume.default;
  return Math.min(100, Math.max(0, value)) / 100;
}

/**
 * The least time from the stop sound to an insertion for the done sound to
 * play: a dictation inserted at once is already over when the stop sounds.
 */
export const DONE_MIN_AFTER_STOP_MS = 2_000;

/**
 * Whether the done sound plays for a dictation inserted at `now`, after the
 * last stop sound played at `stoppedAt`. Without a stop sound heard first,
 * as while it still waits for quieted audio to come back, it does not.
 */
export function donePlays(stoppedAt: number | null, now: number): boolean {
  return stoppedAt !== null && now - stoppedAt >= DONE_MIN_AFTER_STOP_MS;
}
