import { t } from "@lingui/core/macro";

import { commands as dictation } from "@anlg/plugin-dictation";
import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useDictationStatus } from "./state";

import { useConfigValue } from "~/shared/config";

// The indicator's notices fade after 3 seconds: a held key keeps its own up.
const NOTICE_REFRESH_MS = 2_500;

// Sets the mute key one change at a time, in order.
let configuring: Promise<unknown> = Promise.resolve();

function configureMute(shortcut: string | null) {
  configuring = configuring
    .then(() => shortcuts.configureMute(shortcut))
    .then((result) => {
      if (result.status === "error")
        console.warn("[dictation] the mute key is unavailable", result.error);
    })
    .catch(console.error);
}

/** The key that mutes a dictation while held, while it is on. */
export function useMuteShortcut() {
  const enabled = useConfigValue("dictation_mute_enabled");
  const shortcut = useConfigValue("dictation_mute_shortcut");
  return enabled && shortcut ? shortcut : null;
}

/**
 * Holding the mute key while a dictation records mutes it without ending
 * it: what the microphone hears meanwhile is left out, and the indicator
 * says so until the key is released.
 */
export function DictationMute() {
  const shortcut = useMuteShortcut();
  return <MuteKey key={shortcut ?? ""} shortcut={shortcut} />;
}

function MuteKey({ shortcut }: { shortcut: string | null }) {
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
    configureMute(shortcut);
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
      configureMute(null);
    };
  });
  return null;
}
