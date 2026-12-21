import { Trans } from "@lingui/react/macro";

import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** Offer to record when an app turns the camera on. Off by default. */
export function CameraDetectionSetting({ disabled }: { disabled: boolean }) {
  const enabled = useConfigValue("camera_meeting_detect");
  const setEnabled = useSetSettingValue("camera_meeting_detect");
  return (
    <SettingSwitchRow
      id="camera-detection"
      title={<Trans>Camera detection</Trans>}
      description={
        <Trans>
          Offer to record when an app turns your camera on, as in a video call.
          Works on Windows and Linux.
        </Trans>
      }
      checked={enabled}
      onChange={setEnabled}
      disabled={disabled}
    />
  );
}
