import { platform } from "@tauri-apps/plugin-os";

import { commands as annotate } from "@anlg/plugin-annotate";

import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";

/** Annotate records on macOS, Windows and Linux, not in the App Store build. */
export function annotateAvailable() {
  return (
    ["macos", "windows", "linux"].includes(platform()) && !isAppStoreBuild()
  );
}

/**
 * Annotate on Linux: the desktop's sharing dialog picks the screen, there is
 * no permission to allow ahead, and the capsule and ink are in the video.
 */
export function annotateOnLinux() {
  return platform() === "linux";
}

/** Annotate on a Mac: the only one with a permission and names for clicks. */
export function annotateOnMac() {
  return platform() === "macos";
}

/** What an annotation records, from the setting; anything else is the screen. */
export function annotateTarget(value: string): "screen" | "area" | "window" {
  return value === "area" || value === "window" ? value : "screen";
}

/** The ink's colours; blue is what clicks and pointing are shown in. */
export const INK_COLORS = [
  "#ff3b30",
  "#ff9500",
  "#ffd60a",
  "#34c759",
  "#bf5af2",
  "#ffffff",
] as const;
export type InkColor = (typeof INK_COLORS)[number];

/** The ink's colour from the setting; anything else is red. */
export function annotateInkColor(value: string | null | undefined): InkColor {
  return INK_COLORS.find((color) => color === value) ?? INK_COLORS[0];
}

/** The movies an annotation can be made of here. */
export function annotateVideoExtensions() {
  return annotateOnLinux()
    ? ["mp4", "mov", "m4v", "webm", "mkv"]
    : ["mp4", "mov", "m4v"];
}

export async function openScreenRecordingSettings() {
  const result = await annotate.openScreenRecordingSettings();
  if (result.status === "error") throw new Error(result.error);
}

/** Annotate's shortcuts while it is on, which dictation's must not reuse. */
export function useAnnotateShortcuts(): string[] {
  const enabled = useConfigValue("annotate_enabled");
  const shortcut = useConfigValue("annotate_shortcut");
  const paste = useConfigValue("annotate_paste_shortcut");
  const pen = useConfigValue("annotate_pen_shortcut");
  return enabled && annotateAvailable() ? [shortcut, paste, pen] : [];
}
