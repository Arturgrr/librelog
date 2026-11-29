import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useDictationStatus } from "./state";

// Follows the pause the tray keeps, so every shortcut is released while
// paused and registered again once resumed.
export function ShortcutPauseSync() {
  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events.shortcutsPausedEvent
      .listen(({ payload }) =>
        useDictationStatus.setState({ shortcutsPaused: payload.paused }),
      )
      .then(async (stop) => {
        if (disposed) {
          stop();
          return;
        }
        unlisten = stop;
        const paused = await shortcuts.shortcutsPaused();
        if (!disposed) useDictationStatus.setState({ shortcutsPaused: paused });
      })
      .catch((error) => console.error("[shortcuts] pause", error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  });
  return null;
}
