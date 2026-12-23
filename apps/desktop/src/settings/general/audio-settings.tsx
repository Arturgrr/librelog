import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { TRANSCRIPT_RETENTION_OPTIONS } from "~/services/transcript-retention";
import { setSettingValue, useSetSettingValues } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

const SYSTEM_DEFAULT_DEVICE = "__system_default_device__";

export function AudioDeviceRow({
  title,
  description,
  value,
  devices,
  onChange,
}: {
  title: ReactNode;
  description: ReactNode;
  value: string;
  devices: string[];
  onChange: (value: string) => void;
}) {
  const availableDevices = [...new Set(devices)].sort((a, b) =>
    a.localeCompare(b),
  );
  const selectedDeviceUnavailable =
    Boolean(value) && !availableDevices.includes(value);
  if (selectedDeviceUnavailable) {
    availableDevices.unshift(value);
  }

  return (
    <SettingRow title={title} description={description}>
      {(labelProps) => (
        <Select
          value={value || SYSTEM_DEFAULT_DEVICE}
          onValueChange={(device) =>
            onChange(device === SYSTEM_DEFAULT_DEVICE ? "" : device)
          }
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent className="max-h-64">
            <SelectItem value={SYSTEM_DEFAULT_DEVICE}>
              <Trans>Current default</Trans>
            </SelectItem>
            {availableDevices.map((device) => (
              <SelectItem key={device} value={device}>
                {device}
                {selectedDeviceUnavailable && device === value ? (
                  <>
                    {" "}
                    <Trans>(Unavailable — using current default)</Trans>
                  </>
                ) : null}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

const AUDIO_RETENTION_OPTIONS = [
  "none",
  "oneDay",
  "threeDays",
  "oneWeek",
  "oneMonth",
  "forever",
] as const;

export function AudioRetentionRow() {
  const value = useConfigValue("audio_retention") || "forever";
  const setValues = useSetSettingValues();
  const onChange = (next: string) =>
    setValues({ audio_retention: next, save_recordings: next !== "none" });
  const { t } = useLingui();
  const copyByValue = {
    none: t`Don't save`,
    oneDay: t`1 day`,
    threeDays: t`3 days`,
    oneWeek: t`1 week`,
    oneMonth: t`1 month`,
    forever: t`Forever`,
  } as const;

  return (
    <SettingRow
      id="audio-retention"
      title={<Trans>Audio file retention</Trans>}
      description={
        <Trans>Choose how long recordings stay on this device.</Trans>
      }
    >
      {(labelProps) => (
        <Select value={value} onValueChange={onChange}>
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {AUDIO_RETENTION_OPTIONS.map((option) => (
              <SelectItem key={option} value={option}>
                {copyByValue[option]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

export function TranscriptRetentionRow() {
  const { t } = useLingui();
  const value = useConfigValue("transcript_retention");
  const copyByValue = {
    oneWeek: t`1 week`,
    oneMonth: t`1 month`,
    threeMonths: t`3 months`,
    oneYear: t`1 year`,
    forever: t`Forever`,
  } as const;

  return (
    <SettingRow
      id="transcript-retention"
      title={<Trans>Transcript retention</Trans>}
      description={
        <Trans>
          Delete a meeting's transcript for good once the meeting is this old.
          Notes, summaries and recordings stay.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={value}
          onValueChange={(next) =>
            void setSettingValue("transcript_retention", next)
          }
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {TRANSCRIPT_RETENTION_OPTIONS.map((option) => (
              <SelectItem key={option} value={option}>
                {copyByValue[option]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}
