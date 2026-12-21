import { Trans } from "@lingui/react/macro";

import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** Keep a log of the apps in front while a meeting records. Off by default. */
export function MeetingAppLogSetting() {
  const enabled = useConfigValue("meeting_app_log");
  const setEnabled = useSetSettingValue("meeting_app_log");
  return (
    <SettingSwitchRow
      id="meeting-app-log"
      title={<Trans>Log apps used during meetings</Trans>}
      description={
        <Trans>
          Note which app was in front while a meeting recorded, to see later
          what you had open. Stays on this device.
        </Trans>
      }
      checked={enabled}
      onChange={setEnabled}
    />
  );
}
