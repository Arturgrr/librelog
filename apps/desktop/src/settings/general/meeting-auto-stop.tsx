import { Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { useSetSettingValue } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

const SILENCE_MINUTES = [0, 10, 20, 30, 60];
const MAX_HOURS = [0, 1, 2, 3, 4, 6, 8];

/**
 * Stops a meeting left recording: after a stretch with nothing heard, or
 * after a length you choose, each after a minute's countdown you can cancel.
 * The 12-hour limit applies regardless.
 */
export function MeetingAutoStopSettings() {
  const { t } = useLingui();
  const silence = useConfigValue("meeting_silence_stop_minutes");
  const setSilence = useSetSettingValue("meeting_silence_stop_minutes");
  const hours = useConfigValue("meeting_max_duration_hours");
  const setHours = useSetSettingValue("meeting_max_duration_hours");
  const silenceLabel = (minutes: number) =>
    minutes === 0
      ? t`Never`
      : minutes === 60
        ? t`After 1 hour`
        : t`After ${minutes} minutes`;
  const hoursLabel = (option: number) =>
    option === 0
      ? t`At 12 hours`
      : option === 1
        ? t`After 1 hour`
        : t`After ${option} hours`;

  return (
    <>
      <SettingRow
        id="meeting-silence-stop"
        title={<Trans>Stop after silence</Trans>}
        description={
          <Trans>
            Stop recording when nothing has been heard on your microphone or
            your computer's audio for this long. You get a minute to keep
            recording first.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={String(SILENCE_MINUTES.includes(silence) ? silence : 0)}
            onValueChange={(option) => setSilence(Number(option))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {SILENCE_MINUTES.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {silenceLabel(option)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <SettingRow
        id="meeting-max-duration"
        title={<Trans>Stop after</Trans>}
        description={
          <Trans>
            Stop recording a meeting that has run this long. You get a minute to
            keep recording first. Every recording stops at 12 hours.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={String(MAX_HOURS.includes(hours) ? hours : 0)}
            onValueChange={(option) => setHours(Number(option))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {MAX_HOURS.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {hoursLabel(option)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
    </>
  );
}
