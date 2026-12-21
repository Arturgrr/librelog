import { Trans } from "@lingui/react/macro";

import { useSetSettingValue } from "~/settings/queries";
import { SettingRow, SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { AUTO_RECORD_APPS } from "~/stt/auto-record";

export function AutoRecordAppsSetting() {
  const selected = useConfigValue("auto_record_meeting_apps");
  const setSelected = useSetSettingValue("auto_record_meeting_apps");

  return (
    <div className="flex flex-col gap-2">
      <SettingRow
        id="always-record-apps"
        title={<Trans>Always record calls from</Trans>}
        description={
          <Trans>
            Start recording as soon as a call starts in these apps, instead of
            asking. Calls in a browser need Accessibility to be recognized.
          </Trans>
        }
        controlWidth="content"
      >
        {() => null}
      </SettingRow>
      <div className="flex flex-wrap gap-x-4 gap-y-2">
        {AUTO_RECORD_APPS.map(({ key, name }) => (
          <label
            key={key}
            className="flex cursor-pointer items-center gap-1.5 text-xs"
          >
            <input
              type="checkbox"
              className="accent-primary"
              checked={selected.includes(key)}
              onChange={(event) =>
                setSelected(
                  JSON.stringify(
                    event.target.checked
                      ? [...new Set([...selected, key])]
                      : selected.filter((value) => value !== key),
                  ),
                )
              }
            />
            {name}
          </label>
        ))}
      </div>
    </div>
  );
}

export function ForgotToRecordSetting() {
  const value = useConfigValue("forgot_to_record_autostart");
  const setValue = useSetSettingValue("forgot_to_record_autostart");

  return (
    <SettingSwitchRow
      id="forgot-to-record"
      title={<Trans>Record when you forgot to</Trans>}
      description={
        <Trans>
          When a call starts while a note that was never recorded is open, start
          recording it after 5 seconds, with a button to cancel.
        </Trans>
      }
      checked={value}
      onChange={setValue}
    />
  );
}
