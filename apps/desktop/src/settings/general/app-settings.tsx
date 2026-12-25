import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { PortableCopySettings } from "./portable-copy";

import { SettingToggle } from "~/settings/toggle";
import { useConfigValue } from "~/shared/config";
import { portableDataFolder } from "~/shared/portable";
import { canSelfUpdate } from "~/shared/self-update";

/** How Librelog opens and where it stays while it runs. */
export function AppSettingsView({
  appStoreBuild,
  trayIconsHidden = false,
}: {
  appStoreBuild: boolean;
  /** The desktop shows no tray icons: GNOME without AppIndicator. */
  trayIconsHidden?: boolean;
}) {
  const isMacos = platform() === "macos";
  const showTrayIcon = useConfigValue("show_tray_icon");

  return (
    <>
      <PortableCopySettings />
      {!appStoreBuild && !portableDataFolder() && (
        <SettingToggle
          setting="autostart"
          id="start-at-login"
          title={<Trans>Start Librelog at login</Trans>}
          description={<Trans>Have Librelog ready when you sign in.</Trans>}
        />
      )}
      {isMacos && (
        <SettingToggle
          setting="show_app_in_dock"
          id="show-in-dock"
          title={<Trans>Show app in Dock</Trans>}
          description={
            <Trans>
              Show Librelog in the Dock and app switcher while its window is
              open.
            </Trans>
          }
        />
      )}
      <SettingToggle
        setting="show_tray_icon"
        id="show-tray-icon"
        title={<Trans>Show tray icon</Trans>}
        description={
          isMacos ? (
            <Trans>
              Open Librelog from the menu bar, where it keeps running after you
              close the window.
            </Trans>
          ) : trayIconsHidden ? (
            <Trans>
              GNOME shows tray icons only with the AppIndicator extension. Until
              it's on, closing the window minimizes Librelog instead of hiding
              it. To quit Librelog, choose File › Quit Librelog or press Control
              + Q.
            </Trans>
          ) : undefined
        }
      />
      {showTrayIcon && !trayIconsHidden && (
        <SettingToggle
          setting="start_in_tray"
          id="start-in-tray"
          title={
            isMacos ? (
              <Trans>Open in the menu bar only</Trans>
            ) : (
              <Trans>Open in the tray only</Trans>
            )
          }
          description={
            <Trans>
              Librelog starts without opening its window. Open it from the icon
              when you need it.
            </Trans>
          }
        />
      )}
    </>
  );
}

/** Whether this copy updates itself: the App Store and portable copies don't. */
export function AutomaticUpdatesSetting({
  appStoreBuild,
}: {
  appStoreBuild: boolean;
}) {
  const automatic = useConfigValue("automatic_updates");
  if (appStoreBuild || portableDataFolder()) return null;
  return (
    <>
      <SettingToggle
        setting="automatic_updates"
        id="auto-update"
        title={<Trans>Automatically install updates</Trans>}
        description={
          <Trans>
            Stay current with updates installed the next time Librelog opens.
          </Trans>
        }
      />
      {automatic && canSelfUpdate() && (
        <SettingToggle
          setting="restart_to_update"
          id="restart-to-update"
          title={<Trans>Restart by itself to update</Trans>}
          description={
            <Trans>
              When an update is ready, Librelog restarts to install it after a
              30-second countdown you can stop. It waits for recordings and
              dictations to finish.
            </Trans>
          }
        />
      )}
    </>
  );
}
