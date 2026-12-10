import { Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { FUZZY_SENSITIVITIES, fuzzySensitivity } from "~/dictation/refine";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import {
  DICTIONARY_STRENGTHS,
  type DictionaryStrength,
  parseDictionaryStrength,
} from "~/stt/keywords";

export function DictionaryStrengthSetting() {
  const { t } = useLingui();
  const strength = parseDictionaryStrength(
    useConfigValue("personalization_dictionary_strength"),
  );
  const setStrength = useSetSettingValue("personalization_dictionary_strength");
  const labels: Record<DictionaryStrength, string> = {
    off: t({ message: "Off", context: "dictionary strength" }),
    light: t({ message: "Light", context: "dictionary strength" }),
    normal: t({ message: "Normal", context: "dictionary strength" }),
    strong: t({ message: "Strong", context: "dictionary strength" }),
  };

  return (
    <SettingRow
      id="dictionary-strength"
      title={<Trans>Strength</Trans>}
      description={
        <Trans>
          How strongly speech-to-text leans on these terms. Stronger catches
          more of them, but may write a term where you said a similar word.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select value={strength} onValueChange={setStrength}>
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {DICTIONARY_STRENGTHS.map((option) => (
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

export function DictionaryFuzzySetting() {
  const { t } = useLingui();
  const sensitivity = fuzzySensitivity(
    useConfigValue("personalization_dictionary_fuzzy"),
  );
  const setSensitivity = useSetSettingValue("personalization_dictionary_fuzzy");
  const labels = {
    off: t({ message: "Off", context: "dictionary close matches" }),
    low: t({ message: "Low", context: "dictionary close matches" }),
    medium: t({ message: "Medium", context: "dictionary close matches" }),
    high: t({ message: "High", context: "dictionary close matches" }),
  };

  return (
    <SettingRow
      id="dictionary-close-matches"
      title={<Trans>Close matches in dictation</Trans>}
      description={
        <Trans>
          Writes a word your dictation spelled a little differently, or that
          sounds like a term, as the term, such as "Kubernetis" for
          "Kubernetes". Higher catches more, but may change a word you meant.
          Short terms and numbers are left alone.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select value={sensitivity} onValueChange={setSensitivity}>
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {FUZZY_SENSITIVITIES.map((option) => (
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

export function DictionaryInMeetingsSetting() {
  const checked =
    useConfigValue("personalization_dictionary_meetings") === true;
  const setChecked = useSetSettingValue("personalization_dictionary_meetings");

  return (
    <SettingSwitchRow
      title={<Trans>Fix misheard spellings in meetings</Trans>}
      description={
        <Trans>
          Meetings always hear these terms. This also spells each term exactly
          as written here, misheard spellings and close matches included, in the
          transcript saved after a meeting, a re-transcription or an imported
          recording, and in the meeting's summary.
        </Trans>
      }
      checked={checked}
      onChange={setChecked}
    />
  );
}
