import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { PrivateDataSettings } from "./private-data";

import { DEVICE_AUTH_REASON } from "~/lock/auth";
import { useAppLock } from "~/lock/store";
import { Permissions } from "~/settings/general/permissions";
import { SettingsPage } from "~/settings/page";
import {
  useSetSettingValues,
  useStoredSettingValuesQuery,
} from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { resolveConfigValue } from "~/shared/config";

export function SettingsPrivacy() {
  const { t } = useLingui();
  return (
    <SettingsPage
      title={<Trans>Privacy and permissions</Trans>}
      sections={[
        { id: "privacy", label: t`Privacy`, content: <PrivacySettings /> },
        { id: "permissions", label: t`Permissions`, content: <Permissions /> },
      ]}
    />
  );
}

function PrivacySettings() {
  const { t } = useLingui();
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
  const privacyMode = resolveConfigValue("privacy_mode", settingsQuery.data);
  const canHideFromShare = platform() !== "linux";
  const authAvailable = available === true;
  const lockAppDescription = !authAvailable
    ? t`Device authentication is not available on this computer.`
    : platform() === "windows"
      ? t`Require Windows Hello face, PIN, or password when opening Librelog.`
      : t`Require Touch ID or your password when opening Librelog.`;

  return (
    <>
      <section className="flex flex-col gap-4">
        <SettingSwitchRow
          id="privacy-mode"
          title={t`Privacy Mode`}
          description={t`Until you turn it off, dictations stay out of your history and learning, dictation reads nothing on screen, from the clipboard or from earlier dictations, calls are neither recorded automatically nor announced, and Annotate stays off. Dictation itself keeps working.`}
          checked={privacyMode}
          onChange={(next) => setSettingValues({ privacy_mode: next })}
        />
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

      <PrivateDataSettings
        value={resolveConfigValue("privacy_redact_kinds", settingsQuery.data)}
      />
    </>
  );
}
