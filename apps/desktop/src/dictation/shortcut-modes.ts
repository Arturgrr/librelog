import type { DictationShortcut, ShortcutMode } from "@anlg/plugin-shortcut";

import { useCleanupPrompts } from "./cleanup-prompts";

import { useScreenHistoryShortcuts } from "~/screen-history/system";
import { setSettingValues } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

/** Hold or double-tap first, as Hex lists them. */
export const SHORTCUT_MODES = [
  "holdOrDoubleTap",
  "hold",
  "tap",
  "doubleTap",
] as const satisfies readonly ShortcutMode[];

/** The main dictation shortcut and four more. */
export const MAX_DICTATION_SHORTCUTS = 5;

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

/**
 * The shortcuts that dictate as the first one does but for something else,
 * each empty while unbound.
 */
export function useExtraDictationShortcuts() {
  return {
    raw: useConfigValue("dictation_raw_shortcut"),
    cleanup: useConfigValue("dictation_cleanup_shortcut"),
    memo: useConfigValue("dictation_memo_shortcut"),
  };
}

/** Every shortcut that dictates, the extra ones included. */
export function useTakenDictationShortcuts() {
  const shortcuts = useConfigValue("dictation_shortcuts");
  const extras = useExtraDictationShortcuts();
  return [...shortcuts, ...Object.values(extras).filter(Boolean)];
}

/**
 * The shortcuts that paste the last dictation as heard, repeat it, and make
 * a cleanup prompt the active one, each while set. They give their keys up
 * to every other shortcut.
 */
export function useActionShortcutKeys() {
  const pasteRaw = useConfigValue("dictation_paste_raw_shortcut");
  const repeat = useConfigValue("dictation_repeat_shortcut");
  const codingTask = useConfigValue("coding_task_shortcut");
  const voiceChat = useConfigValue("voice_chat_shortcut");
  const prompts = useCleanupPrompts();
  return [
    pasteRaw,
    repeat,
    codingTask,
    voiceChat,
    ...prompts.map((prompt) => prompt.shortcut),
  ].filter(Boolean);
}

/**
 * Shortcuts that hold their keys only some of the time: typed text, the
 * meeting shortcut and the action shortcuts give their keys up to any
 * shortcut registered later, and cancel is taken only while a dictation
 * records. Settings keeps the others off their keys.
 */
export function useGivingWayShortcuts() {
  const typedText = useConfigValue("dictation_typed_text_shortcut");
  const meeting = useConfigValue("meeting_shortcut");
  const cancel = useConfigValue("dictation_cancel_shortcut");
  const actions = useActionShortcutKeys();
  const history = useScreenHistoryShortcuts();
  return [typedText, meeting, cancel, ...actions, ...history].filter(Boolean);
}

/**
 * Saves the shortcuts with their modes. Builds before modes read only the
 * first shortcut and the Hands-free switch, which is kept to what the first
 * shortcut's mode is closest to there: on for Tap and Double tap.
 */
export function persistDictationShortcuts(entries: DictationShortcut[]) {
  return setSettingValues({
    dictation_shortcuts: JSON.stringify(entries.map((entry) => entry.shortcut)),
    dictation_shortcut: entries[0]?.shortcut,
    dictation_shortcut_modes: JSON.stringify(
      entries.map((entry) => entry.mode),
    ),
    dictation_hands_free: entries[0] ? isHandsFree(entries[0].mode) : true,
  });
}
