import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";
import { platform } from "@tauri-apps/plugin-os";

import { annotateAvailable, annotateOnLinux } from "~/annotate/system";
import { captureAvailable, captureOnLinux } from "~/capture/system";
import { screenHistoryAvailable } from "~/screen-history/system";
import type { SettingKey } from "~/settings/schema";
import type { SettingId } from "~/settings/search-index";

export const SHORTCUT_GROUPS = {
  general: msg`General`,
  notes: msg`Notes and meetings`,
  dictation: msg`Dictation`,
  annotate: msg`Annotate`,
  capture: msg`Captures`,
  assistant: msg`Assistant`,
} satisfies Record<string, MessageDescriptor>;
export type ShortcutGroupId = keyof typeof SHORTCUT_GROUPS;

/**
 * What a shortcut may be made of. `app` works only inside Librelog;
 * `dictation` also takes modifiers alone, mouse buttons and double taps;
 * `cancel`, `mute` and `suggestion` may be a key alone, since they are taken
 * from other apps only while they have something to do; `action` is any key
 * with a modifier; `hold` is modifiers alone, held down while the mouse does
 * something.
 */
export type ShortcutKind =
  | "app"
  | "dictation"
  | "action"
  | "cancel"
  | "mute"
  | "suggestion"
  | "hold";

export type ShortcutDefinition = {
  key: SettingKey;
  id: SettingId;
  group: ShortcutGroupId;
  kind: ShortcutKind;
  title: MessageDescriptor;
  description?: () => MessageDescriptor;
  /** The switch that turns the shortcut off; the bindings keep it otherwise. */
  switchKey?: SettingKey;
  /** The switch of its feature: while that is off, its keys are free. */
  featureKey?: SettingKey;
  /** The id its alternatives register with; the others register their own. */
  alternative?: string;
  available?: () => boolean;
};

const definitions = [
  {
    key: "command_palette_shortcut",
    id: "command-palette-shortcut",
    group: "general",
    kind: "app",
    title: msg`Command palette shortcut`,
    description: () =>
      msg`Lists everything Librelog can do, such as starting a meeting or opening a settings page. Works while Librelog is in front.`,
  },
  {
    key: "meeting_shortcut",
    id: "meeting-shortcut",
    group: "notes",
    kind: "action",
    title: msg`Meeting shortcut`,
    description: () =>
      msg`Starts recording a meeting in a new note from any app, and stops the meeting being recorded.`,
    alternative: "meeting",
  },
  {
    key: "dictation_shortcuts",
    id: "dictation-shortcuts",
    group: "dictation",
    kind: "dictation",
    title: msg`Dictation shortcuts`,
    description: () =>
      msg`Each one starts dictation, the way its mode says. Modifiers alone and mouse buttons work too.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_raw_shortcut",
    id: "raw-dictation-shortcut",
    group: "dictation",
    kind: "dictation",
    title: msg`Dictate without processing`,
    description: () =>
      msg`Types exactly what was heard, skipping replacements, Dictionary spellings, styles, AI and spoken commands.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_cleanup_shortcut",
    id: "cleanup-dictation-shortcut",
    group: "dictation",
    kind: "dictation",
    title: msg`Dictate with AI cleanup`,
    description: () =>
      msg`Cleans up the dictation with your AI model even while Clean up with AI is off.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_memo_shortcut",
    id: "memo-shortcut",
    group: "dictation",
    kind: "dictation",
    title: msg`Voice memo`,
    description: () =>
      msg`Saves what you say as a new note in Librelog instead of typing it.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_cancel_shortcut",
    id: "cancel-shortcut",
    group: "dictation",
    kind: "cancel",
    title: msg`Cancel shortcut`,
    description: () =>
      platform() === "linux"
        ? msg`Cancels the dictation you are recording, or else the last one still being transcribed. On Wayland, use Control + Alt + period instead.`
        : msg`Cancels the dictation you are recording, or else the last one still being transcribed. A dictation longer than 10 seconds asks for a second press.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_mute_shortcut",
    id: "mute-shortcut",
    group: "dictation",
    kind: "mute",
    title: msg`Hold to mute`,
    description: () =>
      platform() === "linux"
        ? msg`While dictating, hold the mute key to leave out what the microphone hears until you let go. Not available on Wayland.`
        : msg`While dictating, hold the mute key to leave out what the microphone hears until you let go.`,
    switchKey: "dictation_mute_enabled",
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_paste_last_shortcut",
    id: "paste-last-shortcut",
    group: "dictation",
    kind: "action",
    title: msg`Paste last dictation`,
    description: () =>
      msg`Pastes your last dictation into the focused app again. Hold it to choose which dictation to paste.`,
    switchKey: "dictation_paste_last_enabled",
    featureKey: "dictation_enabled",
    alternative: "paste-last",
  },
  {
    key: "dictation_paste_raw_shortcut",
    id: "paste-raw-shortcut",
    group: "dictation",
    kind: "action",
    title: msg`Paste last dictation as heard`,
    description: () =>
      msg`Pastes your last dictation exactly as it was heard, before cleanup, prompts, replacements or spoken commands.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_repeat_shortcut",
    id: "repeat-dictation-shortcut",
    group: "dictation",
    kind: "action",
    title: msg`Repeat last dictation`,
    description: () =>
      msg`Processes the words of your last dictation again with the settings, prompt and app of now, and types the result.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_undo_shortcut",
    id: "undo-dictation-shortcut",
    group: "dictation",
    kind: "action",
    title: msg`Undo last dictation`,
    description: () =>
      msg`Erases the text your last dictation typed, as long as it is still right before the cursor.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "dictation_typed_text_shortcut",
    id: "typed-text-shortcut",
    group: "dictation",
    kind: "action",
    title: msg`Clean up typed text`,
    description: () =>
      msg`Select text in any app and press it: your AI model cleans it up as it would a dictation.`,
    featureKey: "dictation_enabled",
    alternative: "typed-text",
    available: () => platform() !== "windows",
  },
  {
    key: "dictation_preset_shortcut",
    id: "switch-preset-shortcut",
    group: "dictation",
    kind: "action",
    title: msg`Switch preset`,
    description: () =>
      msg`Switches dictation to the next preset. During a dictation, the switch waits until it finishes.`,
    featureKey: "dictation_enabled",
    alternative: "preset",
  },
  {
    key: "dictation_scratchpad_shortcut",
    id: "scratchpad-shortcut",
    group: "dictation",
    kind: "action",
    title: msg`Scratchpad`,
    description: () =>
      msg`Opens a small notes window that stays in front of other apps, and puts it away when pressed again.`,
    featureKey: "dictation_enabled",
  },
  {
    key: "autocomplete_shortcut",
    id: "autocomplete-shortcut",
    group: "dictation",
    kind: "suggestion",
    title: msg`Accept a suggestion`,
    description: () =>
      platform() === "linux"
        ? msg`Types the autocomplete suggestion, and only while one shows. On Wayland it needs Ctrl, Alt or Super, and is always taken.`
        : msg`Types the autocomplete suggestion, and only while one shows; the rest of the time the key works as usual.`,
    featureKey: "autocomplete_enabled",
  },
  {
    key: "annotate_shortcut",
    id: "annotate-shortcut",
    group: "annotate",
    kind: "action",
    title: msg`Annotate shortcut`,
    description: () =>
      annotateOnLinux()
        ? msg`Press to start recording the screen you share, and again to finish. While recording, hold it to draw, for up to 8 seconds at a time.`
        : msg`Press to start recording the display under the pointer, and again to finish. While recording, hold it to draw.`,
    featureKey: "annotate_enabled",
    alternative: "annotate",
    available: annotateAvailable,
  },
  {
    key: "annotate_paste_shortcut",
    id: "annotate-paste-shortcut",
    group: "annotate",
    kind: "action",
    title: msg`Paste last annotation shortcut`,
    description: () =>
      msg`Pastes the contact sheet's file path, then the summary, into the focused app.`,
    featureKey: "annotate_enabled",
    alternative: "annotate-paste",
    available: annotateAvailable,
  },
  {
    key: "annotate_pen_shortcut",
    id: "annotate-pen-shortcut",
    group: "annotate",
    kind: "action",
    title: msg`Pen shortcut`,
    description: () =>
      annotateOnLinux()
        ? msg`Turns drawing on or off while recording; the rest of the time the keys type as usual. Not available on Wayland.`
        : msg`Turns drawing on or off while recording; the rest of the time the keys type as usual.`,
    featureKey: "annotate_enabled",
    available: annotateAvailable,
  },
  {
    key: "capture_shortcut_area",
    id: "capture-area-shortcut",
    group: "capture",
    kind: "action",
    title: msg`Capture area`,
    description: () =>
      captureOnLinux()
        ? msg`Opens your desktop's screenshot tool, where you pick an area, a window or the screen.`
        : msg`Drag over what you want. Space switches to picking a window.`,
    featureKey: "capture_enabled",
    alternative: "capture-area",
    available: captureAvailable,
  },
  {
    key: "capture_shortcut_fullscreen",
    id: "capture-fullscreen-shortcut",
    group: "capture",
    kind: "action",
    title: msg`Capture full screen`,
    description: () =>
      captureOnLinux()
        ? msg`Takes the whole screen at once.`
        : msg`Takes the display under the pointer at once.`,
    featureKey: "capture_enabled",
    alternative: "capture-fullscreen",
    available: captureAvailable,
  },
  {
    key: "capture_shortcut_window",
    id: "capture-window-shortcut",
    group: "capture",
    kind: "action",
    title: msg`Capture window`,
    description: () =>
      captureOnLinux()
        ? msg`Opens your desktop's screenshot tool, where you pick the window.`
        : msg`Click the window you want.`,
    featureKey: "capture_enabled",
    alternative: "capture-window",
    available: captureAvailable,
  },
  {
    key: "capture_shortcut_record",
    id: "capture-record-shortcut",
    group: "capture",
    kind: "action",
    title: msg`Record screen`,
    description: () =>
      msg`Records a movie of an area, a window or the whole screen. Press it again to stop.`,
    featureKey: "capture_enabled",
    alternative: "capture-record",
    available: captureAvailable,
  },
  {
    key: "capture_shortcut_gif",
    id: "capture-gif-shortcut",
    group: "capture",
    kind: "action",
    title: msg`Record GIF`,
    description: () => msg`Records an animated GIF. Press it again to stop.`,
    featureKey: "capture_enabled",
    alternative: "capture-gif",
    available: captureAvailable,
  },
  {
    key: "capture_draw_shortcut",
    id: "capture-draw-shortcut",
    group: "capture",
    kind: "hold",
    title: msg`Draw while recording`,
    description: () =>
      msg`While recording the screen, hold it and drag to draw. The drawing fades by itself and shows in the movie. Typing with it works as usual.`,
    featureKey: "capture_enabled",
    available: () => captureAvailable() && !captureOnLinux(),
  },
  {
    key: "replay_shortcut",
    id: "replay-shortcut",
    group: "capture",
    kind: "action",
    title: msg`Save replay shortcut`,
    description: () => msg`Saves the last 15 seconds as a video, in any app.`,
    featureKey: "replay_enabled",
    alternative: "replay",
    available: screenHistoryAvailable,
  },
  {
    key: "screen_memory_shortcut",
    id: "screen-memory-shortcut",
    group: "capture",
    kind: "action",
    title: msg`Pause screen memory shortcut`,
    description: () => msg`Pauses the screen memory, or resumes it.`,
    featureKey: "screen_memory_enabled",
    alternative: "screen-memory",
    available: screenHistoryAvailable,
  },
  {
    key: "voice_chat_shortcut",
    id: "voice-chat-shortcut",
    group: "assistant",
    kind: "action",
    title: msg`Voice chat shortcut`,
    description: () =>
      msg`Opens the chat and starts listening. Press it again to end.`,
  },
  {
    key: "coding_task_shortcut",
    id: "coding-task-shortcut",
    group: "assistant",
    kind: "action",
    title: msg`Speak a task`,
    description: () =>
      msg`Press it, say what the coding agent should do and press it again. You check the text before it runs. Needs dictation on.`,
    featureKey: "dictation_enabled",
  },
] as const satisfies readonly ShortcutDefinition[];

export type ShortcutKey = (typeof definitions)[number]["key"];
export const SHORTCUTS: readonly (ShortcutDefinition & {
  key: ShortcutKey;
})[] = definitions;

export function shortcutDefinition(key: ShortcutKey) {
  return SHORTCUTS.find((definition) => definition.key === key)!;
}

/** The shortcuts this computer can use. */
export function availableShortcuts() {
  return SHORTCUTS.filter((definition) => definition.available?.() ?? true);
}

/**
 * A key taken only while its feature has something to do never fights with
 * the others for it.
 */
export function heldInContext(kind: ShortcutKind) {
  return (
    kind === "cancel" ||
    kind === "mute" ||
    kind === "suggestion" ||
    kind === "hold"
  );
}
