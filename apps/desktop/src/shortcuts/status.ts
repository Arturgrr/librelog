import type { ShortcutKey } from "./registry";

import { useAnnotateStatus } from "~/annotate/state";
import { useCaptureStatus } from "~/capture/state";
import { useActionShortcutsStatus } from "~/dictation/action-shortcuts";
import { useAutocompleteStatus } from "~/dictation/autocomplete";
import { usePasteLastStatus } from "~/dictation/paste-last";
import { useDictationPresetStatus } from "~/dictation/preset-switch";
import { useTypedTextStatus } from "~/dictation/typed-text";
import { useMeetingShortcutStatus } from "~/stt/meeting-shortcut";

/** Why the system didn't take a shortcut that passed its checks, if it didn't. */
export function useRegistrationError(key: ShortcutKey) {
  const errors: Partial<Record<ShortcutKey, string | null>> = {
    dictation_paste_last_shortcut: usePasteLastStatus((state) => state.error),
    dictation_preset_shortcut: useDictationPresetStatus((state) => state.error),
    dictation_typed_text_shortcut: useTypedTextStatus((state) => state.error),
    autocomplete_shortcut: useAutocompleteStatus((state) => state.keyError),
    meeting_shortcut: useMeetingShortcutStatus((state) => state.error),
    annotate_shortcut: useAnnotateStatus((state) => state.error),
    capture_shortcut_area: useCaptureStatus((state) => state.error),
  };
  const action = useActionShortcutsStatus((state) => state.error);
  return ACTIONS.has(key) ? action : (errors[key] ?? null);
}

const ACTIONS = new Set<ShortcutKey>([
  "dictation_paste_raw_shortcut",
  "dictation_repeat_shortcut",
  "dictation_undo_shortcut",
  "dictation_scratchpad_shortcut",
  "coding_task_shortcut",
  "voice_chat_shortcut",
]);
