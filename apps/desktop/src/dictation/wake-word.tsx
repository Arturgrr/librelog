import { useQuery } from "@tanstack/react-query";
import { Channel } from "@tauri-apps/api/core";
import { create } from "zustand";

import {
  commands as dictation,
  type WakePhrases,
  type WakeUpdate,
} from "@anlg/plugin-dictation";
import { commands as tray, events as trayEvents } from "@anlg/plugin-tray";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useSpokenRules } from "./refine";
import { shortcutsReleased, useDictationStatus } from "./state";

import { useVoiceChat } from "~/chat/voice/state";
import { setSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { useListener } from "~/stt/contexts";
import { localSttQueries } from "~/stt/useLocalSttModel";

/** The catalog's small models, the most accurate multilingual one first. */
export const WAKE_WORD_MODELS = [
  "gguf-whisper-base",
  "gguf-whisper-tiny",
  "gguf-whisper-base.en",
  "gguf-whisper-tiny.en",
] as const;

export type WakeWordModel = (typeof WAKE_WORD_MODELS)[number];

export function wakeWordModel(stored: string): WakeWordModel {
  return (
    WAKE_WORD_MODELS.find((model) => model === stored) ?? WAKE_WORD_MODELS[0]
  );
}

const LOCK_CHECK_MS = 3_000;

export type WakeWordState =
  | { type: "off" }
  | { type: "noModel" }
  | { type: "paused"; reason: "meeting" | "voiceChat" | "locked" | "shortcuts" }
  | { type: "starting" }
  | { type: "listening" }
  | { type: "failed"; message: string };

export const useWakeWordState = create<{
  state: WakeWordState;
  /** It needs the microphone open. */
  listens: boolean;
}>(() => ({ state: { type: "off" }, listens: false }));

function useWakePhrases(): WakePhrases {
  const { languages } = useSpokenRules();
  const start = useConfigValue("dictation_wake_phrase");
  const stop = useConfigValue("dictation_stop_phrase_text");
  return {
    start: start.trim() || null,
    stop: stop.trim() || null,
    languages: languages.filter((language) => language !== "auto"),
  };
}

/** What keeps the wake word from listening now; null while it should. */
function useWakeWordHeldBy(): WakeWordState | null {
  const model = wakeWordModel(useConfigValue("dictation_wake_model"));
  const meeting = useListener(
    (state) => state.live.status !== "inactive" || state.live.loading,
  );
  const voiceChat = useVoiceChat((state) => state.state !== null);
  const shortcuts = useDictationStatus(shortcutsReleased);
  const downloaded = useQuery(localSttQueries.isDownloaded(model));
  const locked = useQuery({
    queryKey: ["dictation", "screen-locked"],
    queryFn: () => dictation.screenLocked(),
    refetchInterval: LOCK_CHECK_MS,
    refetchIntervalInBackground: true,
  });
  if (!downloaded.data)
    return downloaded.isPending ? { type: "starting" } : { type: "noModel" };
  if (meeting) return { type: "paused", reason: "meeting" };
  if (voiceChat) return { type: "paused", reason: "voiceChat" };
  if (locked.data) return { type: "paused", reason: "locked" };
  if (shortcuts) return { type: "paused", reason: "shortcuts" };
  return null;
}

/**
 * Listens for the wake phrase while it is on, and for the stop phrase while a
 * dictation records. It stops, and lets go of the microphone, during a
 * meeting, while the screen is locked and while the shortcuts are paused.
 */
export function WakeWord() {
  const enabled = useConfigValue("dictation_wake_word");
  return enabled ? <EnabledWakeWord /> : null;
}

function EnabledWakeWord() {
  const held = useWakeWordHeldBy();
  const phrases = useWakePhrases();
  const model = wakeWordModel(useConfigValue("dictation_wake_model"));
  if (held) return <WakeWordHeld key={JSON.stringify(held)} state={held} />;
  return (
    <WakeWordListener
      key={JSON.stringify([model, phrases])}
      model={model}
      phrases={phrases}
    />
  );
}

function WakeWordHeld({ state }: { state: WakeWordState }) {
  useMountEffect(() => {
    useWakeWordState.setState({ state });
    return () => useWakeWordState.setState({ state: { type: "off" } });
  });
  return null;
}

// Started and stopped one change at a time, so a stop never lands on the
// listener after it.
let changes: Promise<unknown> = Promise.resolve();

function change(run: () => Promise<unknown>) {
  changes = changes
    .then(run)
    .catch((error) => console.error("[dictation] wake word", error));
}

function WakeWordListener({
  model,
  phrases,
}: {
  model: WakeWordModel;
  phrases: WakePhrases;
}) {
  useMountEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;
    const set = (state: WakeWordState) => useWakeWordState.setState({ state });
    const updates = new Channel<WakeUpdate>();
    updates.onmessage = (update) => {
      if (!mounted) return;
      const { control } = useDictationStatus.getState();
      switch (update.type) {
        case "listening":
          set({ type: "listening" });
          break;
        case "start":
          void control?.run("start");
          break;
        case "stop":
          control?.stopHeard({
            phrase: phrases.stop,
            languages: phrases.languages,
            heard: true,
          });
          break;
        case "failed":
          set({ type: "failed", message: update.message });
          change(() => tray.setTrayWakeWord(false));
          break;
      }
    };
    useWakeWordState.setState({ state: { type: "starting" }, listens: true });
    change(async () => {
      if (!mounted) return;
      await dictation.startWakeWord(model, phrases, updates);
      await tray.setTrayWakeWord(true);
    });
    void trayEvents.wakeWordOffEvent
      .listen(() => {
        void setSettingValue("dictation_wake_word", false).catch(console.error);
      })
      .then((stop) => {
        if (mounted) unlisten = stop;
        else stop();
      })
      .catch((error) => console.error("[dictation] wake word tray", error));
    return () => {
      mounted = false;
      unlisten?.();
      // Dictation itself may be off now, and nothing else says so.
      useWakeWordState.setState({ state: { type: "off" }, listens: false });
      change(async () => {
        await dictation.stopWakeWord();
        await tray.setTrayWakeWord(false);
      });
    };
  });
  return null;
}
