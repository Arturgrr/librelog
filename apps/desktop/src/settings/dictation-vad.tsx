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

export const VAD_THRESHOLDS = [0.3, 0.4, 0.5, 0.6, 0.7] as const;
export const VAD_MIN_SILENCE_MS = [300, 600, 1000, 1500, 2000] as const;

function closest(value: number, options: readonly number[]) {
  return options.reduce((best, option) =>
    Math.abs(option - value) < Math.abs(best - value) ? option : best,
  );
}

/** Advanced tuning of the speech detector dictation uses. */
export function DictationVadSettings() {
  const { t } = useLingui();
  const threshold = closest(
    useConfigValue("dictation_vad_threshold"),
    VAD_THRESHOLDS,
  );
  const setThreshold = useSetSettingValue("dictation_vad_threshold");
  const silence = closest(
    useConfigValue("dictation_vad_min_silence_ms"),
    VAD_MIN_SILENCE_MS,
  );
  const setSilence = useSetSettingValue("dictation_vad_min_silence_ms");
  const thresholdLabels: Record<(typeof VAD_THRESHOLDS)[number], string> = {
    0.3: t`Most sensitive`,
    0.4: t`More sensitive`,
    0.5: t`Default`,
    0.6: t`Less sensitive`,
    0.7: t`Least sensitive`,
  };

  return (
    <>
      <SettingRow
        id="speech-detection-sensitivity"
        title={<Trans>Speech detection sensitivity</Trans>}
        description={
          <Trans>
            Advanced. How readily dictation counts sound as speech. More
            sensitive hears quiet or distant voices, but may take noise for
            speech; less sensitive ignores more background noise.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={String(threshold)}
            onValueChange={(option) => setThreshold(Number(option))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {VAD_THRESHOLDS.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {thresholdLabels[option]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <SettingRow
        id="speech-detection-silence"
        title={<Trans>Silence that ends speech</Trans>}
        description={
          <Trans>
            Advanced. How long a pause must last before the speech detector
            treats it as the end of what you said. Longer keeps slow speakers
            together; shorter drops pauses sooner.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={String(silence)}
            onValueChange={(option) => setSilence(Number(option))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {VAD_MIN_SILENCE_MS.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {option === 600 ? t`${option} ms (default)` : t`${option} ms`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
    </>
  );
}
