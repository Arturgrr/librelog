import { t } from "@lingui/core/macro";

import { commands as dictation } from "@anlg/plugin-dictation";
import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useDictationStatus } from "./state";

import { useShortcutKeys } from "~/shortcuts/bindings";

// The indicator's notices fade after 3 seconds: a held key keeps its own up.
const NOTICE_REFRESH_MS = 2_500;

// Sets the mute key one change at a time, in order.
let configuring: Promise<unknown> = Promise.resolve();

function configureMute(keys: string[]) {
  configuring = configuring
    .then(() => shortcuts.configureMute(keys))
    .then((result) => {
      if (result.status === "error")
        console.warn("[dictation] the mute key is unavailable", result.error);
    })
    .catch(console.error);
}

/**
 * Holding the mute key while a dictation records mutes it without ending
 * it: what the microphone hears meanwhile is left out, and the indicator
 * says so until the key is released.
 */
export function DictationMute() {
  const keys = useShortcutKeys("dictation_mute_shortcut");
  return <MuteKey key={keys.join()} keys={keys} />;
}

function MuteKey({ keys }: { keys: string[] }) {
  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let refresh: ReturnType<typeof setInterval> | undefined;
    const notice = (text: string) =>
      void dictation.hud({ type: "notice", text }).catch(() => {});
    const setMuted = (muted: boolean) => {
      clearInterval(refresh);
      void dictation.setDictationMuted(muted).catch(console.error);
      if (!muted) {
        notice("");
        return;
      }
      const text = t`Microphone muted`;
      notice(text);
      refresh = setInterval(() => notice(text), NOTICE_REFRESH_MS);
    };
    configureMute(keys);
    void events.muteShortcutEvent
      .listen(({ payload }) => {
        if (useDictationStatus.getState().capturing) setMuted(payload.muted);
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      });
    // The recorder unmutes each new dictation itself.
    const unsubscribe = useDictationStatus.subscribe((state, previous) => {
      if (previous.capturing && !state.capturing) clearInterval(refresh);
    });
    return () => {
      disposed = true;
      unlisten?.();
      unsubscribe();
      clearInterval(refresh);
      configureMute([]);
    };
  });
  return null;
}
