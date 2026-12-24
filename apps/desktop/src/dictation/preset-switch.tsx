import { t } from "@lingui/core/macro";
import { useState } from "react";
import { create } from "zustand";

import {
  commands as dictationCommands,
  events as dictationEvents,
} from "@anlg/plugin-dictation";
import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { commands as tray } from "@anlg/plugin-tray";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  createKeyboardLayoutSwitcher,
  parseKeyboardLayoutPresets,
} from "./keyboard-layout";
import { waitForDictationCleanup } from "./lifecycle";
import {
  type DictationMode,
  modelSwitchAtStart,
  parseModeRestore,
} from "./modes";
import { waitForPasteLastCleanup } from "./paste-last";
import {
  activePresetIndex,
  type DictationPreset,
  parseDictationPresets,
  presetLabel,
} from "./presets";
import { shortcutsReleased, useDictationStatus } from "./state";

import { localizeExternalMessage } from "~/i18n/external-messages";
import {
  getStoredSettingValues,
  setSettingValues,
  useSettingsReady,
} from "~/settings/queries";
import { resolveConfigValues, useConfigValue } from "~/shared/config";
import { listenerStore } from "~/store/zustand/listener/instance";
import {
  STT_SELECTION_KEYS,
  sttSelection,
  useSttFeatureSelection,
} from "~/stt/features";
import { holdLocalModel } from "~/stt/local-model-hold";

// Long enough for the next dictation to find the model loaded.
const PRESET_HOLD_MS = 5 * 60_000;

export const useDictationPresetStatus = create<{ error: string | null }>(
  () => ({ error: null }),
);

let registration: Promise<void> = Promise.resolve();
let trayUpdates: Promise<void> = Promise.resolve();
let switching: Promise<void> = Promise.resolve();
let keyboardWatch: Promise<void> = Promise.resolve();
// A preset picked by hand wins over a keyboard layout switch still waiting.
let cancelKeyboardSwitch = () => {};
// The preset to switch to once the dictation or meeting in progress is done.
let deferred: number | null = null;
let releaseHold = () => {};

export function waitForDictationPresetCleanup() {
  return registration;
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

// A new model mid-dictation would transcribe the recording, or the ones
// waiting, with another model than the one it started with.
function dictating() {
  const { capturing, pending } = useDictationStatus.getState();
  return capturing || pending > 0;
}

// A meeting transcribes with the same provider and model until it ends.
function meetingRecording() {
  const { status } = listenerStore.getState().live;
  return status === "active" || status === "finalizing";
}

async function apply(preset: DictationPreset) {
  await setSettingValues({
    dictation_stt_provider: preset.provider,
    dictation_stt_model: preset.model,
    dictation_preset_active: preset.id,
  });
  releaseHold();
  releaseHold = holdLocalModel(preset, PRESET_HOLD_MS);
  toast(presetLabel(preset));
}

function queueSwitch(
  pick: (presets: DictationPreset[], from: number) => number | null,
) {
  switching = switching
    .then(async () => {
      const values = resolveConfigValues(
        [
          "dictation_presets",
          "dictation_preset_active",
          ...STT_SELECTION_KEYS,
        ] as const,
        await getStoredSettingValues(),
      );
      const presets = parseDictationPresets(values.dictation_presets);
      if (presets.length < 2) return;
      const from =
        deferred ??
        activePresetIndex(
          presets,
          values.dictation_preset_active,
          sttSelection("dictation", values),
        );
      const index = pick(presets, from);
      const preset = index === null ? undefined : presets[index];
      if (index === null || !preset) return;
      if (dictating() || meetingRecording()) {
        deferred = index;
        const label = presetLabel(preset);
        toast(
          dictating()
            ? t`Switching to ${label} after this dictation.`
            : t`Switching to ${label} after this meeting.`,
        );
        return;
      }
      deferred = null;
      await apply(preset);
    })
    .catch((error) => {
      toast.error(describe(error));
    });
  return switching;
}

/**
 * Switches dictation to the preset at `request`, or to the one after the
 * preset in use when `request` is null. During a dictation the switch waits
 * for it, and every dictation waiting to be transcribed, to finish; during a
 * meeting, for the meeting to end.
 */
export function switchDictationPreset(request: number | null) {
  return queueSwitch((presets, from) => request ?? (from + 1) % presets.length);
}

/** As `switchDictationPreset`, to the preset `id` unless it is in use. */
export function switchToDictationPreset(id: string) {
  return queueSwitch((presets, from) => {
    const index = presets.findIndex((preset) => preset.id === id);
    return index === -1 || index === from ? null : index;
  });
}

/**
 * Switches to the speech model a dictation starting now in `mode` records
 * with (see `modelSwitchAtStart`), unless an earlier dictation is still being
 * transcribed or a meeting records: they keep theirs, and this dictation
 * uses the model in use. Resolves the model it switched to, or null.
 */
export function switchModelForDictation(
  mode: DictationMode | null,
): Promise<{ provider: string; model: string } | null> {
  const switched = switching.then(async () => {
    const values = resolveConfigValues(
      [
        "dictation_presets",
        "dictation_preset_active",
        "dictation_mode_restore",
        ...STT_SELECTION_KEYS,
      ] as const,
      await getStoredSettingValues(),
    );
    const presets = parseDictationPresets(values.dictation_presets);
    const stored = parseModeRestore(values.dictation_mode_restore);
    const selected = sttSelection("dictation", values);
    const decision = modelSwitchAtStart({
      mode,
      presets,
      selection: {
        provider: selected.provider ?? "",
        model: selected.model ?? "",
        presetId: values.dictation_preset_active,
      },
      restore: stored,
    });
    const restore = decision.restore ? JSON.stringify(decision.restore) : "";
    if (decision.type === "keep") {
      if (restore !== (stored ? JSON.stringify(stored) : ""))
        await setSettingValues({ dictation_mode_restore: restore });
      return null;
    }
    if (useDictationStatus.getState().pending > 0 || meetingRecording())
      return null;
    const { to } = decision;
    deferred = null;
    cancelKeyboardSwitch();
    await setSettingValues({
      dictation_stt_provider: to.provider,
      dictation_stt_model: to.model,
      dictation_preset_active: to.presetId,
      dictation_mode_restore: restore,
    });
    const preset = presets.find((preset) => preset.id === to.presetId);
    if (preset && preset.provider === to.provider && preset.model === to.model)
      toast(presetLabel(preset));
    return { provider: to.provider, model: to.model };
  });
  switching = switched.then(
    () => {},
    () => {},
  );
  return switched;
}

export function DictationPresetLifecycle() {
  const settingsReady = useSettingsReady();
  const dictationEnabled = useConfigValue("dictation_enabled");
  const presets = parseDictationPresets(useConfigValue("dictation_presets"));
  const shortcut = useConfigValue("dictation_preset_shortcut");
  const released = useDictationStatus(shortcutsReleased);

  if (!settingsReady || !dictationEnabled || presets.length < 2) return null;
  return (
    <>
      <PresetRequests />
      <KeyboardLayoutSwitch />
      <PresetTray />
      {shortcut && !released && (
        <PresetShortcut key={shortcut} shortcut={shortcut} />
      )}
    </>
  );
}

function PresetRequests() {
  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events.dictationPresetEvent
      .listen(({ payload }) => {
        cancelKeyboardSwitch();
        void switchDictationPreset(payload.preset);
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      });
    const applyDeferred = () => {
      if (deferred === null || dictating() || meetingRecording()) return;
      const index = deferred;
      deferred = null;
      void switchDictationPreset(index);
    };
    const unsubscribeDictation = useDictationStatus.subscribe(applyDeferred);
    const unsubscribeMeeting = listenerStore.subscribe(applyDeferred);
    return () => {
      disposed = true;
      unlisten?.();
      unsubscribeDictation();
      unsubscribeMeeting();
      deferred = null;
      releaseHold();
      releaseHold = () => {};
    };
  });
  return null;
}

type KeyboardLayoutSwitcher = ReturnType<typeof createKeyboardLayoutSwitcher>;

function KeyboardLayoutSwitch() {
  const enabled = useConfigValue("dictation_preset_keyboard_switch");
  const layouts = parseKeyboardLayoutPresets(
    useConfigValue("dictation_preset_keyboard_layouts"),
  );
  const settings = { enabled, layouts };
  const [switcher] = useState(() =>
    createKeyboardLayoutSwitcher({
      settings,
      onSwitch: (id) => void switchToDictationPreset(id),
    }),
  );
  useMountEffect(() => {
    cancelKeyboardSwitch = switcher.manualChoice;
    return () => {
      cancelKeyboardSwitch = () => {};
      switcher.dispose();
    };
  });
  return (
    <>
      <KeyboardLayoutSettings
        key={JSON.stringify(settings)}
        settings={settings}
        switcher={switcher}
      />
      {enabled && <KeyboardLayoutWatch switcher={switcher} />}
    </>
  );
}

function KeyboardLayoutSettings({
  settings,
  switcher,
}: {
  settings: { enabled: boolean; layouts: Record<string, string> };
  switcher: KeyboardLayoutSwitcher;
}) {
  useMountEffect(() => switcher.configure(settings));
  return null;
}

// Started and stopped in order, so a quick remount does not end watching.
function watchKeyboardLayout(on: boolean) {
  keyboardWatch = keyboardWatch
    .then(async () => {
      unwrap(await dictationCommands.watchKeyboardLayout(on));
    })
    .catch((error) => console.error("[dictation-preset] keyboard", error));
}

function KeyboardLayoutWatch({
  switcher,
}: {
  switcher: KeyboardLayoutSwitcher;
}) {
  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void dictationEvents.keyboardLayoutEvent
      .listen(({ payload }) => switcher.layoutChanged(payload.id))
      .then((stop) => {
        if (disposed) return stop();
        unlisten = stop;
        watchKeyboardLayout(true);
      });
    return () => {
      disposed = true;
      if (unlisten) {
        unlisten();
        watchKeyboardLayout(false);
      }
    };
  });
  return null;
}

function PresetTray() {
  const presets = parseDictationPresets(useConfigValue("dictation_presets"));
  const activeId = useConfigValue("dictation_preset_active");
  const { provider, model } = useSttFeatureSelection("dictation");
  const index = activePresetIndex(presets, activeId, { provider, model });
  const menu = {
    title: t`Dictation preset`,
    items: presets.map(presetLabel),
    active: index === -1 ? null : index,
  };
  return <PresetTrayMenu key={JSON.stringify(menu)} menu={menu} />;
}

function showTrayPresets(
  menu: { title: string; items: string[]; active: number | null } | null,
) {
  trayUpdates = trayUpdates
    .then(async () => {
      unwrap(await tray.setTrayDictationPresets(menu));
    })
    .catch((error) => console.error("[dictation-preset] tray menu", error));
}

function PresetTrayMenu({
  menu,
}: {
  menu: { title: string; items: string[]; active: number | null };
}) {
  useMountEffect(() => {
    showTrayPresets(menu);
    return () => showTrayPresets(null);
  });
  return null;
}

// Registered after the dictation and paste-last shortcuts, which it gives
// way to, and released while a shortcut recorder listens for keys.
function PresetShortcut({ shortcut }: { shortcut: string }) {
  useMountEffect(() => {
    let disposed = false;
    registration = registration
      .then(() => waitForDictationCleanup())
      .then(() => waitForPasteLastCleanup())
      .then(async () => {
        if (disposed) return;
        unwrap(await shortcuts.configureDictationPreset(shortcut));
        useDictationPresetStatus.setState({ error: null });
      })
      .catch((error) => {
        if (disposed) return;
        const message = describe(error);
        useDictationPresetStatus.setState({ error: message });
        toast.error(message);
      });
    return () => {
      disposed = true;
      useDictationPresetStatus.setState({ error: null });
      registration = registration
        .then(async () => {
          unwrap(await shortcuts.configureDictationPreset(null));
        })
        .catch((error) =>
          console.error("[dictation-preset] unregister", error),
        );
    };
  });
  return null;
}
