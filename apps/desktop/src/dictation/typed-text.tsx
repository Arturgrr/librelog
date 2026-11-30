import { t } from "@lingui/core/macro";
import { platform } from "@tauri-apps/plugin-os";
import { useRef } from "react";
import { create } from "zustand";

import { commands as dictation, type HudEvent } from "@anlg/plugin-dictation";
import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { copyDictation } from "./clipboard";
import { normalizeHudBottomGap, normalizeHudPosition } from "./hud-position";
import { rankDictationKeywords } from "./learning";
import { waitForDictationCleanup } from "./lifecycle";
import { waitForPasteLastCleanup } from "./paste-last";
import {
  typedTextReplacement,
  typedTextRequest,
  useCleanupPreferences,
  useSpokenRules,
  type RefineOptions,
} from "./refine";
import { shortcutsReleased, useDictationStatus } from "./state";

import { refineDictation } from "~/ai/dictation-refine";
import { useDictationCleanupModel } from "~/ai/hooks/useLLMConnection";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useSettingsReady } from "~/settings/queries";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";

export const useTypedTextStatus = create<{ error: string | null }>(() => ({
  error: null,
}));

let registration: Promise<void> = Promise.resolve();
let running = false;

export function waitForTypedTextCleanup() {
  return registration;
}

/** Windows can't read the selected text in another app yet. */
export function typedTextAvailable() {
  return platform() !== "windows";
}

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

export function TypedTextLifecycle() {
  const settingsReady = useSettingsReady();
  const dictationEnabled = useConfigValue("dictation_enabled");
  const shortcut = useConfigValue("dictation_typed_text_shortcut");
  const released = useDictationStatus(shortcutsReleased);

  if (!settingsReady || !dictationEnabled || !shortcut || !typedTextAvailable())
    return null;
  return (
    <>
      <TypedTextRequests />
      {!released && <TypedTextShortcut key={shortcut} shortcut={shortcut} />}
    </>
  );
}

// Reads the person's choices when the shortcut fires, as a dictation does
// when it starts.
function TypedTextRequests() {
  const latest = {
    dictionary: useConfigValue("personalization_dictionary_terms"),
    replacements: useConfigValue("personalization_dictionary_replacements"),
    vocabulary: useDictionaryEntries(),
    learning: useConfigValue("dictation_learning"),
    weights: useConfigValue("dictation_term_weights"),
    context: useConfigValue("dictation_context"),
    exclusions: useConfigValue("dictation_context_exclusions"),
    outputMode: useConfigValue("dictation_output_mode"),
    hudPosition: useConfigValue("dictation_hud_position"),
    hudFollowPointer: useConfigValue("dictation_hud_follow_pointer"),
    hudBottomGap: useConfigValue("dictation_hud_bottom_gap"),
    model: useDictationCleanupModel(),
    preferences: useCleanupPreferences(),
    spoken: useSpokenRules(),
  };
  const current = useRef(latest);
  current.current = latest;

  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const transform = async () => {
      if (running) return;
      const status = useDictationStatus.getState();
      // The HUD and the field belong to a dictation until it is typed.
      if (status.phase !== "idle") {
        toast.error(t`Finish dictating before cleaning up typed text.`);
        return;
      }
      if (status.capturingShortcut) return;
      running = true;
      const choices = current.current;
      let hudShown = false;
      let finished: HudEvent = { type: "failed" };
      try {
        const operationId = crypto.randomUUID();
        const field = await dictation.readDictationField({
          operationId,
          context: choices.context,
          selection: true,
          exclusions: choices.exclusions,
        });
        if (!field.selection || !field.fingerprint) {
          toast.error(
            t`Select the text to clean up first. Text in password fields and apps dictation never reads can't be cleaned up.`,
          );
          return;
        }
        const shown = await dictation.hud({
          type: "started",
          position: normalizeHudPosition(choices.hudPosition, platform()),
          followPointer: choices.hudFollowPointer,
          bottomGap: normalizeHudBottomGap(choices.hudBottomGap),
        });
        hudShown = shown.status === "ok";
        if (hudShown) await dictation.hud({ type: "processing" });
        const replacements = choices.replacements || [];
        const options: RefineOptions = {
          cleanup: true,
          voiceEdit: false,
          context: choices.context,
          replacements,
          vocabulary: choices.vocabulary,
          spoken: choices.spoken,
          ...choices.preferences,
        };
        const outcome = await refineDictation({
          model: choices.model,
          request: typedTextRequest({
            operationId,
            selection: field.selection,
            terms: await rankDictationKeywords({
              dictionary: choices.dictionary || [],
              replacements,
              weights: (choices.learning && choices.weights) || null,
            }),
            options,
            field,
            modelReady: choices.model !== null,
          }),
        });
        if (outcome.type === "raw")
          toast.warning(
            outcome.reason === "noModel"
              ? t`No AI model is available for cleanup, so only your Dictionary and style were applied.`
              : t`Your AI model couldn't clean up the selected text, so only your Dictionary and style were applied.`,
          );
        const replacement = typedTextReplacement(field.selection, outcome);
        if (!replacement) {
          finished = { type: "cancelled" };
          if (outcome.type === "cleaned")
            toast(t`The selected text needs no changes.`);
          return;
        }
        if (choices.outputMode === "copy") {
          await copyDictation(replacement);
          finished = { type: "copied", label: t`Copied` };
        } else {
          unwrap(
            await dictation.insertDictation(
              replacement,
              { type: "replaceSelection", fingerprint: field.fingerprint },
              choices.exclusions,
              null,
              null,
            ),
          );
          finished = { type: "completed" };
        }
      } catch (error) {
        toast.error(describe(error));
      } finally {
        running = false;
        if (hudShown) await dictation.hud(finished);
      }
    };
    void events.typedTextEvent
      .listen(() => void transform())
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

// Registered after the dictation and paste-last shortcuts, which it gives
// way to, and released while a shortcut recorder listens for keys.
function TypedTextShortcut({ shortcut }: { shortcut: string }) {
  useMountEffect(() => {
    let disposed = false;
    registration = registration
      .then(() => waitForDictationCleanup())
      .then(() => waitForPasteLastCleanup())
      .then(async () => {
        if (disposed) return;
        unwrap(await shortcuts.configureTypedText(shortcut));
        useTypedTextStatus.setState({ error: null });
      })
      .catch((error) => {
        if (disposed) return;
        const message = describe(error);
        useTypedTextStatus.setState({ error: message });
        toast.error(message);
      });
    return () => {
      disposed = true;
      useTypedTextStatus.setState({ error: null });
      registration = registration
        .then(async () => {
          unwrap(await shortcuts.configureTypedText(null));
        })
        .catch((error) => console.error("[typed-text] unregister", error));
    };
  });
  return null;
}
