import { Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { DictationAudioLimits } from "./audio-limits";
import {
  DICTATION_HISTORY_RETENTIONS,
  type DictationHistoryRetention,
  normalizeRetention,
} from "./store";

import { AppList } from "~/settings/dictation-insertion";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** What the dictation history keeps, and for how long. */
export function DictationHistorySettings() {
  const retention = normalizeRetention(
    useConfigValue("dictation_history_retention"),
  );
  const setRetention = useSetSettingValue("dictation_history_retention");
  const keepAudio = useConfigValue("dictation_history_keep_audio");
  const setKeepAudio = useSetSettingValue("dictation_history_keep_audio");
  const keepCancelled = useConfigValue("dictation_history_keep_cancelled");
  const setKeepCancelled = useSetSettingValue(
    "dictation_history_keep_cancelled",
  );

  return (
    <div className="flex flex-col gap-6">
      <p className="text-muted-foreground text-sm">
        <Trans>
          Each dictation is saved on this computer with its date, the app it
          went to, the model that transcribed it, and its text. Your history
          never leaves this computer.
        </Trans>
      </p>
      <p className="text-muted-foreground text-sm">
        <Trans>
          A dictation that could not be transcribed is kept with its audio for
          24 hours, so you can retry it.
        </Trans>
      </p>
      <RetentionRow value={retention} onChange={setRetention} />
      <MaxCountRow disabled={retention === "off"} />
      <SettingSwitchRow
        id="keep-audio"
        title={<Trans>Keep dictation audio</Trans>}
        description={
          <Trans>
            Also save each dictation's recording on this computer, so you can
            transcribe it again with another model. Audio is deleted with its
            dictation. Turning this off stops saving audio; audio already saved
            stays until its dictation is deleted or expires.
          </Trans>
        }
        checked={keepAudio}
        onChange={setKeepAudio}
        disabled={retention === "off"}
      />
      {keepAudio && retention !== "off" && <DictationAudioLimits />}
      <SettingSwitchRow
        id="keep-cancelled-dictations"
        title={<Trans>Keep cancelled dictations</Trans>}
        description={
          <Trans>
            Save the recording of a dictation you cancel while it records here
            for 24 hours, so you can still transcribe it. One you cancel after
            that, while it is transcribed, is always saved.
          </Trans>
        }
        checked={keepCancelled}
        onChange={setKeepCancelled}
        disabled={retention === "off"}
      />
      <ExcludedApps />
    </div>
  );
}

function ExcludedApps() {
  const { t } = useLingui();
  return (
    <div
      className="flex flex-col gap-2"
      data-setting-id="history-excluded-apps"
    >
      <AppList
        settingKey="dictation_history_excluded_apps"
        label={<Trans>Never save dictations from</Trans>}
        placeholder={t`One app per line, like 1Password or Bitwarden`}
      />
      <p className="text-muted-foreground text-xs">
        <Trans>
          Dictations into these apps, such as your password manager, are
          inserted as usual but never saved to your history, with or without
          their audio.
        </Trans>
      </p>
    </div>
  );
}

function RetentionRow({
  value,
  onChange,
}: {
  value: DictationHistoryRetention;
  onChange: (value: DictationHistoryRetention) => void;
}) {
  const { t } = useLingui();
  const labels: Record<DictationHistoryRetention, string> = {
    off: t`Off`,
    day: t`1 day`,
    week: t`7 days`,
    month: t`30 days`,
    forever: t`Forever`,
  };

  return (
    <SettingRow
      id="dictation-retention"
      title={<Trans>Keep dictations for</Trans>}
      description={
        value === "off" ? (
          <Trans>
            New dictations are not saved. Dictations already saved stay until
            you delete them.
          </Trans>
        ) : (
          <Trans>
            Older dictations and their audio are deleted automatically.
          </Trans>
        )
      }
    >
      {(labelProps) => (
        <Select
          value={value}
          onValueChange={(next) => onChange(normalizeRetention(next))}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {DICTATION_HISTORY_RETENTIONS.map((option) => (
              <SelectItem key={option} value={option}>
                {labels[option]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

const MAX_COUNT_OPTIONS = [0, 100, 500, 1000, 5000] as const;

function MaxCountRow({ disabled }: { disabled: boolean }) {
  const { t } = useLingui();
  const value = useConfigValue("dictation_history_max_count");
  const setValue = useSetSettingValue("dictation_history_max_count");
  const current = MAX_COUNT_OPTIONS.includes(
    value as (typeof MAX_COUNT_OPTIONS)[number],
  )
    ? value
    : 0;

  return (
    <SettingRow
      id="dictation-history-max-count"
      title={<Trans>Keep at most</Trans>}
      description={
        <Trans>
          When the history grows past this many dictations, the oldest are
          deleted. Pinned dictations are always kept.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={String(current)}
          disabled={disabled}
          onValueChange={(next) => setValue(Number(next))}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {MAX_COUNT_OPTIONS.map((option) => (
              <SelectItem key={option} value={String(option)}>
                {option === 0 ? t`No limit` : t`${option} dictations`}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}
