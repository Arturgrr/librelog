import type { RecordingEnvironment } from "@anlg/plugin-dictation";

import { SETTING_DEFINITIONS } from "~/settings/schema";

export const DICTATION_AUDIO_BEHAVIORS = [
  "nothing",
  "mute",
  "duck",
  "pause",
] as const;

export type DictationAudioBehavior = (typeof DICTATION_AUDIO_BEHAVIORS)[number];

/**
 * The behaviours this build can carry out. The App Store build is sandboxed:
 * it may not script Music, Spotify, or VLC, and it leaves out the private
 * browser pause, so on macOS it cannot pause anything.
 */
export function dictationAudioBehaviors({
  os,
  appStore,
}: {
  os: string;
  appStore: boolean;
}): readonly DictationAudioBehavior[] {
  return os === "macos" && appStore
    ? DICTATION_AUDIO_BEHAVIORS.filter((behavior) => behavior !== "pause")
    : DICTATION_AUDIO_BEHAVIORS;
}

export function normalizeDictationAudioBehavior(
  value: string,
  available: readonly DictationAudioBehavior[] = DICTATION_AUDIO_BEHAVIORS,
): DictationAudioBehavior {
  return available.find((behavior) => behavior === value) ?? "nothing";
}

export function normalizeDuckVolume(percent: number): number {
  return Number.isFinite(percent)
    ? Math.round(Math.min(100, Math.max(0, percent)))
    : SETTING_DEFINITIONS.dictation_audio_duck_volume.default;
}

export function recordingEnvironmentConfig({
  behavior,
  duckVolume,
  pauseBrowser,
  speakersOnly = false,
  available,
}: {
  behavior: string;
  duckVolume: number;
  pauseBrowser: boolean;
  speakersOnly?: boolean;
  available?: readonly DictationAudioBehavior[];
}): RecordingEnvironment["config"] {
  const base = { preventSleep: true, speakersOnly };
  switch (normalizeDictationAudioBehavior(behavior, available)) {
    case "mute":
      return { ...base, behavior: { type: "mute" } };
    case "duck":
      return {
        ...base,
        behavior: {
          type: "duck",
          volume: normalizeDuckVolume(duckVolume) / 100,
        },
      };
    case "pause":
      return {
        ...base,
        behavior: { type: "pauseMedia", browsers: pauseBrowser },
      };
    case "nothing":
      return { ...base, behavior: { type: "nothing" } };
  }
}
