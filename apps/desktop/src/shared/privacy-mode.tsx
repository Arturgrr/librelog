import { commands as tray, events } from "@anlg/plugin-tray";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { setSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

export function setPrivacyMode(on: boolean) {
  return setSettingValue("privacy_mode", on);
}

/**
 * Shows Privacy Mode in the tray, and turns it on or off from there. What it
 * pauses reads the `privacy_mode` setting where it happens.
 */
export function PrivacyModeLifecycle() {
  const on = useConfigValue("privacy_mode");
  useMountEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events.privacyModeEvent
      .listen(({ payload }) => {
        void setPrivacyMode(payload.on).catch(console.error);
      })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((error) => console.error("[privacy] tray", error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  });
  return <TrayPrivacyMode key={String(on)} on={on} />;
}

function TrayPrivacyMode({ on }: { on: boolean }) {
  useMountEffect(() => {
    void tray.setTrayPrivacyMode(on).catch(console.error);
  });
  return null;
}
