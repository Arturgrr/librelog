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
import { setSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

export function AudioSettingsView({
  audioRetention,
  microphoneDevice,
  refineSpeakers,
  rememberSpeakers,
}: {
  audioRetention: {
    value: string;
    onChange: (value: string) => void;
  };
  microphoneDevice: {
    value: string;
    devices: string[];
    onChange: (value: string) => void;
  };
  refineSpeakers: {
    value: boolean;
    onChange: (value: boolean) => void;
  };
  rememberSpeakers: {
    value: boolean;
    onChange: (value: boolean) => void;
  };
}) {
  return (
    <div className="flex flex-col gap-4">
      <AudioDeviceRow
        title={<Trans>Microphone</Trans>}
        description={
          <Trans>Choose the microphone that captures your voice.</Trans>
        }
        value={microphoneDevice.value}
        devices={microphoneDevice.devices}
        onChange={microphoneDevice.onChange}
      />
      <AudioRetentionRow
        value={audioRetention.value}
        onChange={audioRetention.onChange}
      />
      <TranscriptRetentionRow />
      <SettingSwitchRow
        id="separate-speakers"
        title={<Trans>Separate speakers after meetings</Trans>}
        description={
          <Trans>
            When a meeting is transcribed live on this Mac, tell apart the
            people who shared your microphone or your computer's audio once it
            ends. Needs saved audio and takes a few minutes after each meeting.
          </Trans>
        }
        checked={refineSpeakers.value}
        onChange={refineSpeakers.onChange}
      />
      <SettingSwitchRow
        id="remember-speakers"
        title={<Trans>Remember speakers</Trans>}
        description={
          <Trans>
            Build voiceprints from meeting audio so speakers you name in a
            transcript are recognized in later meetings. Voiceprints never leave
            this device, and unnamed ones are deleted after 45 days.
          </Trans>
        }
        checked={rememberSpeakers.value}
        onChange={rememberSpeakers.onChange}
      />
    </div>
  );
}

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

function AudioRetentionRow({
  value,
  onChange,
}: {
  value: string;
  onChange: (value: string) => void;
}) {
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

function TranscriptRetentionRow() {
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
