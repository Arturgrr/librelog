import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";

import { commands as localApi } from "@anlg/plugin-local-api";
import { commands as openerCommands } from "@anlg/plugin-opener2";
import { Input } from "@anlg/ui/components/ui/input";

import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue } from "~/shared/config";
import { docsUrl } from "~/shared/links";
import { portableDataFolder } from "~/shared/portable";
import { BROWSER_MEETING_STATUS_QUERY_KEY } from "~/stt/browser-meeting/lifecycle";

const GUIDE_URL = docsUrl("browser-extension");

export function BrowserExtensionSettings() {
  const enabled = useConfigValue("browser_extension_enabled");
  const setEnabled = useSetSettingValue("browser_extension_enabled");
  // The sandbox keeps that build from telling browsers where the app is.
  // On Windows it would take an entry in the registry of each computer.
  if (isAppStoreBuild() || portableDataFolder()) return null;

  return (
    <>
      <SettingSwitchRow
        id="browser-extension"
        title={<Trans>Browser extension</Trans>}
        description={
          <Trans>
            Record a Google Meet call by clicking Librelog in Chrome or Firefox,
            with the names of who speaks. The extension only reads a call after
            you click it.{" "}
            <button
              type="button"
              className="underline underline-offset-2"
              onClick={() => void openerCommands.openUrl(GUIDE_URL, null)}
            >
              How to add it
            </button>
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && <BridgeStatus />}
      {enabled && <CameraSetting />}
    </>
  );
}

function BridgeStatus() {
  const { data } = useQuery({
    queryKey: BROWSER_MEETING_STATUS_QUERY_KEY,
    queryFn: () => localApi.browserMeetingStatus(),
  });
  if (!data) return null;
  const browsers = data.browsers.join(", ");
  return (
    <p className="text-muted-foreground text-xs">
      {data.error ? (
        <Trans>The browser extension can't connect: {data.error}</Trans>
      ) : browsers ? (
        <Trans>Ready for: {browsers}</Trans>
      ) : data.running ? (
        <Trans>
          No supported browser was found. Open one once, then turn this off and
          on again.
        </Trans>
      ) : null}
    </p>
  );
}

function CameraSetting() {
  const { t } = useLingui();
  const camera = useConfigValue("browser_extension_camera");
  const setCamera = useSetSettingValue("browser_extension_camera");

  return (
    <SettingRow
      id="browser-extension-camera"
      title={<Trans>Camera in Google Meet</Trans>}
      description={
        <Trans>
          When a recording starts from the extension, choose this camera in
          Meet. Write its name as Meet shows it, or leave it empty to change
          nothing.
        </Trans>
      }
    >
      {(labelProps) => (
        <Input
          {...labelProps}
          key={camera}
          className={SETTING_CONTROL_CLASS}
          defaultValue={camera}
          placeholder={t`Keep Meet's camera`}
          onBlur={(event) => {
            const next = event.target.value.trim();
            if (next !== camera) setCamera(next);
          }}
        />
      )}
    </SettingRow>
  );
}
