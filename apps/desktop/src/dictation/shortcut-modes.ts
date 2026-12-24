import type { DictationShortcut, ShortcutMode } from "@anlg/plugin-shortcut";

import { useConfigValue } from "~/shared/config";

/** Hold or double-tap first, as Hex lists them. */
export const SHORTCUT_MODES = [
  "holdOrDoubleTap",
  "hold",
  "tap",
  "doubleTap",
] as const satisfies readonly ShortcutMode[];

/** Recording goes on after the key is let go, until the next press. */
export function isHandsFree(mode: ShortcutMode) {
  return mode === "tap" || mode === "doubleTap";
}

function shortcutMode(stored: unknown): ShortcutMode | null {
  return SHORTCUT_MODES.find((mode) => mode === stored) ?? null;
}

/**
 * Each dictation shortcut with its mode. Modes are stored apart from the
 * shortcuts, by position, so builds that read only the shortcuts keep
 * reading them; a shortcut without a mode, as every one was before modes,
 * follows the old Hands-free switch: on is Tap, off is Hold or double-tap,
 * since a double tap locked a held dictation on macOS and some Linux desktops
 * then.
 */
export function dictationShortcutEntries(
  shortcuts: string[],
  modes: string[],
  handsFree: boolean,
): DictationShortcut[] {
  const fallback: ShortcutMode = handsFree ? "tap" : "holdOrDoubleTap";
  return shortcuts.map((shortcut, index) => ({
    shortcut,
    mode: shortcutMode(modes[index]) ?? fallback,
  }));
}

export function useDictationShortcutEntries() {
  return dictationShortcutEntries(
    useConfigValue("dictation_shortcuts"),
    useConfigValue("dictation_shortcut_modes"),
    useConfigValue("dictation_hands_free"),
  );
}
