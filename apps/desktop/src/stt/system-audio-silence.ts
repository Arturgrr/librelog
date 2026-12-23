import { t } from "@lingui/core/macro";

import { commands as detectCommands } from "@anlg/plugin-detect";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { isMeetingCapableMicApp } from "./meeting-apps";
import { isMainWebviewWindow } from "./window-control";

import type { ListenerStore } from "~/store/zustand/listener";

// Levels from 0 to 1 over 60 dB. Computer audio below about -57 dBFS is
// silence; a microphone above about -39 dBFS is someone speaking.
const SYSTEM_AUDIO_SILENT_LEVEL = 0.05;
const MICROPHONE_SPEECH_LEVEL = 0.35;
// Conservative, so a pause in a call never warns: two minutes without any
// computer audio, while you spoke for at least half a minute of them.
export const SYSTEM_AUDIO_SILENT_MS = 120_000;
export const MICROPHONE_SPEECH_MS = 30_000;
const MAX_TICK_MS = 5_000;

type LiveSnapshot = {
  status: string;
  sessionId: string | null;
  amplitude: { mic: number; speaker: number };
  captureHealth: { speaker: boolean | null };
};

/**
 * Whether only the microphone has reached a meeting recording for a while:
 * true once per recording, when the computer's audio stayed silent while
 * you spoke, as a wrong output device or a missing permission leaves it.
 */
export function createSystemAudioSilenceWatch(now: () => number = Date.now) {
  let tracked: {
    sessionId: string;
    lastTick: number;
    silentMs: number;
    speechMs: number;
    warned: boolean;
  } | null = null;

  return (live: LiveSnapshot): boolean => {
    if (live.status !== "active" || !live.sessionId) {
      tracked = null;
      return false;
    }
    const at = now();
    if (tracked?.sessionId !== live.sessionId) {
      tracked = {
        sessionId: live.sessionId,
        lastTick: at,
        silentMs: 0,
        speechMs: 0,
        warned: false,
      };
    }
    const elapsed = Math.min(Math.max(0, at - tracked.lastTick), MAX_TICK_MS);
    tracked.lastTick = at;
    // A system audio channel that failed has its own warning.
    if (
      tracked.warned ||
      live.captureHealth.speaker === false ||
      live.amplitude.speaker >= SYSTEM_AUDIO_SILENT_LEVEL
    ) {
      tracked.silentMs = 0;
      tracked.speechMs = 0;
      return false;
    }
    tracked.silentMs += elapsed;
    if (live.amplitude.mic >= MICROPHONE_SPEECH_LEVEL) {
      tracked.speechMs += elapsed;
    }
    if (
      tracked.silentMs < SYSTEM_AUDIO_SILENT_MS ||
      tracked.speechMs < MICROPHONE_SPEECH_MS
    ) {
      return false;
    }
    tracked.warned = true;
    return true;
  };
}

// A meeting in the room has no computer audio to miss. Where Librelog can't
// tell which apps use the microphone, it warns anyway.
async function probablyOnACall(triggerAppIds: string[] | null) {
  if (triggerAppIds && triggerAppIds.length > 0) return true;
  try {
    const result = await detectCommands.listMicUsingApplications();
    if (result.status === "error") return true;
    return result.data.some(isMeetingCapableMicApp);
  } catch {
    return true;
  }
}

export function useSystemAudioSilenceWarning(store: ListenerStore) {
  useMountEffect(() => {
    if (!isMainWebviewWindow()) {
      return;
    }

    const silent = createSystemAudioSilenceWatch();
    const check = () => {
      const { live } = store.getState();
      if (!silent(live) || !live.sessionId) return;
      const sessionId = live.sessionId;
      void probablyOnACall(live.triggerAppIds).then((onCall) => {
        const current = store.getState().live;
        if (
          !onCall ||
          current.sessionId !== sessionId ||
          current.status !== "active"
        )
          return;
        toast.warning(t`Only your microphone is reaching the recording`, {
          id: `system-audio-silent:${sessionId}`,
          duration: Infinity,
          description: t`Librelog hasn't heard your computer's audio for two minutes while you spoke. If you're on a call, the other side may be missing: check that the call plays through your current output device and that Librelog may record system audio.`,
          action: {
            label: t`Sound check`,
            onClick: () => {
              void import("~/store/zustand/tabs").then(({ useTabs }) =>
                useTabs
                  .getState()
                  .openNew({ type: "settings", state: { tab: "diagnostics" } }),
              );
            },
          },
        });
      });
    };

    const interval = setInterval(check, 1000);
    return () => clearInterval(interval);
  });
}
