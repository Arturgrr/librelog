import { useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { DEVICE_AUTH_REASON } from "~/lock/auth";
import { useAppLock } from "~/lock/store";
import { privacyMessages } from "~/settings/general/app-settings";
import { SettingsPageTitle } from "~/settings/page-title";
import {
  useSetSettingValues,
  useStoredSettingValuesQuery,
} from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { resolveConfigValue } from "~/shared/config";

export function SettingsPrivacy() {
  const { i18n, t } = useLingui();
  const settingsQuery = useStoredSettingValuesQuery();
  const setSettingValues = useSetSettingValues();
  const available = useAppLock((state) => state.available);
  const authenticating = useAppLock((state) => state.authenticating);
  const authenticate = useAppLock((state) => state.authenticate);
  const lockApp = useAppLock((state) => state.lockApp);
  const refreshAvailability = useAppLock((state) => state.refreshAvailability);

  useMountEffect(() => {
    void refreshAvailability();
  });

  if (settingsQuery.error) {
    throw settingsQuery.error;
  }
  if (settingsQuery.isLoading || !settingsQuery.data) {
    return null;
  }

  const lockAppEnabled = resolveConfigValue("lock_app", settingsQuery.data);
  const hideFromShare = resolveConfigValue(
    "hide_windows_from_screen_share",
    settingsQuery.data,
  );
  const canHideFromShare = platform() !== "linux";
  const authAvailable = available === true;
  const lockAppDescription = !authAvailable
    ? t`Device authentication is not available on this computer.`
    : platform() === "windows"
      ? t`Require Windows Hello face, PIN, or password when opening Librelog.`
      : t`Require Touch ID or your password when opening Librelog.`;

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title={i18n._(privacyMessages.title)} />

      <section className="flex flex-col gap-4">
        <SettingSwitchRow
          id="lock-app"
          title={t`Lock app`}
          description={lockAppDescription}
          checked={lockAppEnabled && authAvailable}
          disabled={!authAvailable || authenticating}
          onChange={(next) => {
            void (async () => {
              const canAuth = await refreshAvailability();
              if (!canAuth) return;
              const ok = await authenticate(
                DEVICE_AUTH_REASON.changeLockSettings,
              );
              if (!ok) return;
              setSettingValues({ lock_app: next });
              if (next) lockApp();
            })();
          }}
        />
        <SettingSwitchRow
          id="hide-windows-from-screen-share"
          title={t`Hide windows from screen sharing`}
          description={
            canHideFromShare
              ? t`Leave every Librelog window out of screen sharing, screenshots and screen recordings, as the recording indicators already are. You still see them on your screen.`
              : t`Linux doesn't let apps leave their windows out of screen sharing, so Librelog's windows stay visible to others there.`
          }
          checked={hideFromShare && canHideFromShare}
          disabled={!canHideFromShare}
          onChange={(next) =>
            setSettingValues({ hide_windows_from_screen_share: next })
          }
        />
      </section>
    </div>
  );
}
