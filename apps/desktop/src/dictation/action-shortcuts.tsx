import { t } from "@lingui/core/macro";
import { platform } from "@tauri-apps/plugin-os";
import { useRef } from "react";
import { create } from "zustand";

import { commands as dictation, type HudEvent } from "@anlg/plugin-dictation";
import {
  type ActionShortcut,
  commands as shortcuts,
  events,
} from "@anlg/plugin-shortcut";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  chooseCleanupPrompt,
  cleanupPromptName,
  type CleanupPrompt,
  parseCleanupPrompts,
  useCleanupPrompts,
} from "./cleanup-prompts";
import { codeCommandsOn } from "./code-commands";
import { latestDictation } from "./history/store";
import {
  normalizeHudBottomGap,
  normalizeHudPosition,
  useHudAppearance,
} from "./hud-position";
import { rankDictationKeywords } from "./learning";
import { waitForDictationCleanup } from "./lifecycle";
import {
  type DictationMode,
  modeRules,
  useDictationModes,
  withMode,
} from "./modes";
import { isDictating, waitForPasteLastCleanup } from "./paste-last";
import { waitForDictationPresetCleanup } from "./preset-switch";
import { useActiveDictationPreset } from "./presets";
import {
  fuzzySensitivity,
  refineTranscript,
  useCleanupPreferences,
  useSpokenRules,
} from "./refine";
import { runDictationScripts, useDictationScripts } from "./scripts";
import { shortcutsReleased, useDictationStatus } from "./state";
import { waitForTypedTextCleanup } from "./typed-text";
import { undoLastDictation } from "./undo";

import { useDictationCleanupModel } from "~/ai/hooks/useLLMConnection";
import { toggleVoiceChat } from "~/chat/voice/state";
import { toggleSpokenTask } from "~/coding-agent/voice-task";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { toggleScratchpad } from "~/scratchpad/open";
import {
  getStoredSettingValues,
  setSettingValues,
  useSettingsReady,
} from "~/settings/queries";
import {
  resolveConfigValues,
  useConfigValue,
  useDictionaryEntries,
} from "~/shared/config";
import { useAlternativeShortcuts, useShortcutKeys } from "~/shortcuts/bindings";

export const useActionShortcutsStatus = create<{ error: string | null }>(
  () => ({ error: null }),
);

const PASTE_RAW = "paste-raw";
const REPEAT = "repeat";
const SCRATCHPAD = "scratchpad";
const UNDO = "undo";
const CODING_TASK = "coding-task";
const VOICE_CHAT = "voice-chat";
const PROMPT = "prompt:";

let registration: Promise<void> = Promise.resolve();
let busy = false;

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

function describe(error: unknown) {
  return localizeExternalMessage(
    error instanceof Error ? error.message : String(error),
  );
}

/**
 * The shortcuts that paste the last dictation as heard, repeat it, and make
 * a cleanup prompt the active one, each while set.
 */
export function actionShortcuts({
  pasteRaw,
  repeat,
  scratchpad = [],
  undo = [],
  codingTask = [],
  voiceChat = [],
  prompts,
}: {
  pasteRaw: readonly string[];
  repeat: readonly string[];
  scratchpad?: readonly string[];
  undo?: readonly string[];
  codingTask?: readonly string[];
  voiceChat?: readonly string[];
  prompts: readonly CleanupPrompt[];
}): ActionShortcut[] {
  const each = (id: string, keys: readonly string[]) =>
    keys.map((shortcut) => ({ id, shortcut }));
  return [
    ...each(PASTE_RAW, pasteRaw),
    ...each(REPEAT, repeat),
    ...each(SCRATCHPAD, scratchpad),
    ...each(UNDO, undo),
    ...each(CODING_TASK, codingTask),
    ...each(VOICE_CHAT, voiceChat),
    ...prompts.map((prompt) => ({
      id: `${PROMPT}${prompt.id}`,
      shortcut: prompt.shortcut,
    })),
  ].filter((entry) => entry.shortcut);
}

function useActionShortcuts() {
  return actionShortcuts({
    pasteRaw: useShortcutKeys("dictation_paste_raw_shortcut"),
    repeat: useShortcutKeys("dictation_repeat_shortcut"),
    scratchpad: useShortcutKeys("dictation_scratchpad_shortcut"),
    undo: useShortcutKeys("dictation_undo_shortcut"),
    codingTask: useShortcutKeys("coding_task_shortcut"),
    voiceChat: useShortcutKeys("voice_chat_shortcut"),
    prompts: useCleanupPrompts(),
  });
}

/** Whether the last dictation can be pasted now; says why not. */
function canPaste() {
  if (busy) return false;
  if (isDictating()) {
    toast.error(t`Finish dictating before pasting your last dictation.`);
    return false;
  }
  if (useDictationStatus.getState().capturingShortcut) {
    toast.error(
      t`Finish recording the shortcut before pasting your last dictation.`,
    );
    return false;
  }
  return true;
}

/** The last dictation's words as heard, from the history or this session. */
async function lastHeard() {
  const latest = await latestDictation().catch((error: unknown) => {
    console.error("[action-shortcuts] history", error);
    return null;
  });
  return (
    latest?.rawText.trim() ||
    latest?.text.trim() ||
    useDictationStatus.getState().lastHeard.trim()
  );
}

async function undo() {
  if (busy) return;
  if (isDictating()) {
    toast.error(t`Finish dictating before undoing your last dictation.`);
    return;
  }
  busy = true;
  try {
    const notice = await undoLastDictation();
    if (notice) toast(localizeExternalMessage(notice));
  } catch (error) {
    toast.error(describe(error));
  } finally {
    busy = false;
  }
}

async function pasteRaw() {
  if (!canPaste()) return;
  busy = true;
  try {
    const text = await lastHeard();
    if (!text) {
      toast(t`There's no dictation to paste yet.`);
      return;
    }
    unwrap(await dictation.insertText(text));
  } catch (error) {
    toast.error(describe(error));
  } finally {
    busy = false;
  }
}

/**
 * Makes the prompt `id` the active one, or turns it off when it already is.
 * Says so in a notice, and on the indicator while a dictation records, which
 * it then rewrites.
 */
export async function switchCleanupPrompt(id: string) {
  const values = resolveConfigValues(
    ["dictation_cleanup_prompts", "dictation_cleanup_prompt"] as const,
    await getStoredSettingValues(),
  );
  const prompt = parseCleanupPrompts(values.dictation_cleanup_prompts).find(
    (entry) => entry.id === id,
  );
  if (!prompt) return;
  const on = values.dictation_cleanup_prompt !== id;
  await setSettingValues({ dictation_cleanup_prompt: on ? id : "" });
  const name = cleanupPromptName(prompt);
  const message = on
    ? t`Cleanup prompt: ${name}`
    : t`Cleanup prompt ${name} is off`;
  toast(message);
  if (!useDictationStatus.getState().capturing) return;
  try {
    await dictation.hud({ type: "notice", text: message });
  } catch {
    // The notice already says it.
  }
}

async function readMode(modes: DictationMode[]) {
  const rules = modeRules(modes);
  if (!rules.length) return null;
  try {
    const id = await dictation.readDictationMode(rules);
    return modes.find((mode) => mode.id === id) ?? null;
  } catch {
    return null;
  }
}

async function readFrontmostApp() {
  try {
    const app = await dictation.frontmostApp();
    return app.status === "ok" ? app.data : null;
  } catch {
    return null;
  }
}

export function ActionShortcutsLifecycle() {
  const settingsReady = useSettingsReady();
  const dictationEnabled = useConfigValue("dictation_enabled");
  const alternatives = useAlternativeShortcuts();
  // Voice chat is the only one that works without dictation.
  const list = [
    ...useActionShortcuts().filter(
      ({ id }) => dictationEnabled || id === VOICE_CHAT,
    ),
    ...alternatives,
  ];
  const released = useDictationStatus(shortcutsReleased);

  if (!settingsReady || list.length === 0) return null;
  return (
    <>
      <ActionRequests />
      {!released && (
        <ActionShortcutKeys key={JSON.stringify(list)} list={list} />
      )}
    </>
  );
}

// Reads the person's choices when a shortcut fires, as a dictation does when
// it starts.
function ActionRequests() {
  const preset = useActiveDictationPreset();
  const latest = {
    dictionary: useConfigValue("personalization_dictionary_terms"),
    replacements: useConfigValue("personalization_dictionary_replacements"),
    vocabulary: useDictionaryEntries(),
    fuzzy: fuzzySensitivity(useConfigValue("personalization_dictionary_fuzzy")),
    learning: useConfigValue("dictation_learning"),
    weights: useConfigValue("dictation_term_weights"),
    cleanup: useConfigValue("dictation_cleanup"),
    codeCommands: useConfigValue("dictation_code_commands"),
    prompts: useCleanupPrompts(),
    activePrompt: useConfigValue("dictation_cleanup_prompt"),
    modes: useDictationModes(),
    hudPosition: useConfigValue("dictation_hud_position"),
    hudFollowPointer: useConfigValue("dictation_hud_follow_pointer"),
    hudBottomGap: useConfigValue("dictation_hud_bottom_gap"),
    hudLook: useHudAppearance(),
    model: useDictationCleanupModel(),
    preferences: useCleanupPreferences(),
    spoken: useSpokenRules(preset?.language),
    scripts: useDictationScripts(),
    language: preset?.language ?? null,
  };
  const current = useRef(latest);
  current.current = latest;

  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    // The last dictation's words, processed again with the choices made now
    // and the mode of the app in front, and typed.
    const repeat = async () => {
      if (!canPaste()) return;
      busy = true;
      const choices = current.current;
      let hudShown = false;
      let finished: HudEvent = { type: "failed" };
      try {
        const text = await lastHeard();
        if (!text) {
          toast(t`There's no dictation to repeat yet.`);
          finished = { type: "cancelled" };
          return;
        }
        const [mode, app] = await Promise.all([
          readMode(choices.modes),
          readFrontmostApp(),
        ]);
        const shown = await dictation.hud({
          type: "started",
          position: normalizeHudPosition(choices.hudPosition, platform()),
          followPointer: choices.hudFollowPointer,
          bottomGap: normalizeHudBottomGap(choices.hudBottomGap),
          ...(choices.hudLook && { appearance: choices.hudLook }),
        });
        hudShown = shown.status === "ok";
        if (hudShown) await dictation.hud({ type: "processing" });
        const replacements = choices.replacements || [];
        const options = withMode(
          {
            cleanup: choices.cleanup,
            voiceEdit: false,
            context: false,
            replacements,
            vocabulary: choices.vocabulary,
            fuzzy: choices.fuzzy,
            spoken: {
              ...choices.spoken,
              code: codeCommandsOn({
                enabled: choices.codeCommands,
                mode,
                app,
              }),
            },
            ...choices.preferences,
          },
          mode,
        );
        const prompt = chooseCleanupPrompt({
          prompts: choices.prompts,
          active: choices.activePrompt,
          mode,
        });
        const refined = await refineTranscript({
          operationId: crypto.randomUUID(),
          text,
          terms: await rankDictationKeywords({
            dictionary: choices.dictionary || [],
            replacements,
            weights: (choices.learning && choices.weights) || null,
          }),
          options: { ...options, prompt: prompt?.prompt },
          field: null,
          models: { cleanup: choices.model, edit: null },
          signal: new AbortController().signal,
        });
        if (refined.notice) toast.warning(refined.notice);
        const scripted = await runDictationScripts(
          refined.text,
          choices.scripts,
          { app: app?.name ?? null, language: choices.language },
        );
        unwrap(await dictation.insertText(scripted));
        finished = { type: "completed" };
      } catch (error) {
        toast.error(describe(error));
      } finally {
        busy = false;
        if (hudShown) await dictation.hud(finished);
      }
    };
    void events.actionShortcutEvent
      .listen(({ payload }) => {
        if (payload.id === PASTE_RAW) void pasteRaw();
        else if (payload.id === REPEAT) void repeat();
        else if (payload.id === UNDO) void undo();
        else if (payload.id === CODING_TASK) toggleSpokenTask();
        else if (payload.id === VOICE_CHAT) toggleVoiceChat();
        else if (payload.id === SCRATCHPAD)
          void toggleScratchpad().catch((error) =>
            toast.error(describe(error)),
          );
        else if (payload.id.startsWith(PROMPT))
          void switchCleanupPrompt(payload.id.slice(PROMPT.length)).catch(
            (error) => toast.error(describe(error)),
          );
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  });
  return null;
}

// Registered after every other shortcut, which each take a key it holds, and
// released while a shortcut recorder listens for keys.
function ActionShortcutKeys({ list }: { list: ActionShortcut[] }) {
  useMountEffect(() => {
    let disposed = false;
    registration = registration
      .then(() => waitForDictationCleanup())
      .then(() => waitForPasteLastCleanup())
      .then(() => waitForTypedTextCleanup())
      .then(() => waitForDictationPresetCleanup())
      .then(async () => {
        if (disposed) return;
        unwrap(await shortcuts.configureActions(list));
        useActionShortcutsStatus.setState({ error: null });
      })
      .catch((error) => {
        if (disposed) return;
        const message = describe(error);
        useActionShortcutsStatus.setState({ error: message });
        toast.error(message);
      });
    return () => {
      disposed = true;
      useActionShortcutsStatus.setState({ error: null });
      registration = registration
        .then(async () => {
          unwrap(await shortcuts.configureActions([]));
        })
        .catch((error) =>
          console.error("[action-shortcuts] unregister", error),
        );
    };
  });
  return null;
}
