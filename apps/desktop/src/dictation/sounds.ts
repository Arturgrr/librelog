import type { DictationCue, SoundSet } from "@anlg/plugin-sfx";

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
  "riseFall",
  "custom",
] as const satisfies readonly SoundSet[];

/** A stored set this version doesn't have plays Librelog's own. */
export function normalizeSoundSet(value: string): SoundSet {
  return SOUND_SETS.find((set) => set === value) ?? "librelog";
}

/** The moments of a dictation a custom sound can be chosen for. */
export const CUSTOM_SOUND_CUES = [
  "start",
  "stop",
  "done",
  "error",
  "cancel",
] as const satisfies readonly DictationCue[];

export type CustomSounds = Partial<Record<DictationCue, string>>;

/** The stored files of the Custom set, by moment; anything else is dropped. */
export function parseCustomSounds(json: string): CustomSounds {
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return {};
  }
  if (!parsed || typeof parsed !== "object") return {};
  const sounds: CustomSounds = {};
  for (const cue of CUSTOM_SOUND_CUES) {
    const path = (parsed as Record<string, unknown>)[cue];
    if (typeof path === "string" && path.trim()) sounds[cue] = path;
  }
  return sounds;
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
