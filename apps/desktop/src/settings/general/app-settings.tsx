import { msg } from "@lingui/core/macro";
import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { PortableCopySettings } from "./portable-copy";

import { SettingSwitchRow } from "~/settings/setting-row";
import { portableDataFolder } from "~/shared/portable";

export const privacyMessages = {
  title: msg`Privacy`,
};

interface SettingItem {
  value: boolean;
  onChange: (value: boolean) => void;
  disabled?: boolean;
}

interface AppSettingsViewProps {
  appStoreBuild: boolean;
  autostart: SettingItem;
  automaticUpdates: SettingItem;
  showAppInDock: SettingItem;
  showTrayIcon: SettingItem;
  startInTray?: SettingItem;
  /** The desktop shows no tray icons: GNOME without AppIndicator. */
  trayIconsHidden?: boolean;
}

export function AppSettingsView({
  appStoreBuild,
  autostart,
  automaticUpdates,
  showAppInDock,
  showTrayIcon,
  startInTray,
  trayIconsHidden = false,
}: AppSettingsViewProps) {
  const currentPlatform = platform();
  const isMacos = currentPlatform === "macos";

  return (
    <div className="flex flex-col gap-8">
      <section>
        <div className="flex flex-col gap-4">
          <PortableCopySettings />
          {!appStoreBuild && !portableDataFolder() && (
            <>
              <SettingSwitchRow
                id="start-at-login"
                title={<Trans>Start Librelog at login</Trans>}
                description={
                  <Trans>Have Librelog ready when you sign in.</Trans>
                }
                checked={autostart.value}
                onChange={autostart.onChange}
              />
              <SettingSwitchRow
                id="auto-update"
                title={<Trans>Automatically install updates</Trans>}
                description={
                  <Trans>
                    Stay current with updates installed the next time Librelog
                    opens.
                  </Trans>
                }
                checked={automaticUpdates.value}
                onChange={automaticUpdates.onChange}
              />
            </>
          )}
          {isMacos && (
            <SettingSwitchRow
              id="show-in-dock"
              title={<Trans>Show app in Dock</Trans>}
              description={
                <Trans>
                  Show Librelog in the Dock and app switcher while its window is
                  open.
                </Trans>
              }
              checked={showAppInDock.value}
              onChange={showAppInDock.onChange}
            />
          )}
          <SettingSwitchRow
            id="show-tray-icon"
            title={<Trans>Show tray icon</Trans>}
            description={
              isMacos ? (
                <Trans>
                  Open Librelog from the menu bar, where it keeps running after
                  you close the window.
                </Trans>
              ) : trayIconsHidden ? (
                <Trans>
                  GNOME shows tray icons only with the AppIndicator extension.
                  Until it's on, closing the window minimizes Librelog instead
                  of hiding it. To quit Librelog, choose File › Quit Librelog or
                  press Control + Q.
                </Trans>
              ) : undefined
            }
            checked={showTrayIcon.value}
            onChange={showTrayIcon.onChange}
          />
          {startInTray && showTrayIcon.value && !trayIconsHidden && (
            <SettingSwitchRow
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
                  Librelog starts without opening its window. Open it from the
                  icon when you need it.
                </Trans>
              }
              checked={startInTray.value}
              onChange={startInTray.onChange}
            />
          )}
        </div>
      </section>
    </div>
  );
}
