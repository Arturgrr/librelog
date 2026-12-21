import { Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import {
  CORE_TRANSCRIPTION_LANGUAGE_CODES,
  getBaseLanguageDisplayName,
} from "~/settings/general/language";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

const OFF = "off";

/** The language each dictation is typed in, translated by the cleanup model. */
export function DictationTranslationSetting() {
  const { i18n, t } = useLingui();
  const target = useConfigValue("dictation_translate_to");
  const setTarget = useSetSettingValue("dictation_translate_to");
  const languages = CORE_TRANSCRIPTION_LANGUAGE_CODES.map((code) => ({
    code,
    name: getBaseLanguageDisplayName(code, i18n.locale),
  })).sort((left, right) => left.name.localeCompare(right.name, i18n.locale));

  return (
    <SettingRow
      id="translate-dictation"
      title={<Trans>Translate dictation</Trans>}
      description={
        <Trans>
          Types each dictation in this language, whatever language you speak,
          such as speaking Portuguese and typing English. Your cleanup model
          translates it after cleanup; if it is slow or fails, your words are
          typed as you said them.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={target || OFF}
          onValueChange={(value) => setTarget(value === OFF ? "" : value)}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={OFF}>{t`Don't translate`}</SelectItem>
            {languages.map(({ code, name }) => (
              <SelectItem key={code} value={code}>
                {name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

/** Answers the assistant's questions in a floating panel. Experimental. */
export function DictationAnswerPanelSetting() {
  const assistantName = useConfigValue("dictation_assistant_name").trim();
  const on = useConfigValue("dictation_answer_panel");
  const setOn = useSetSettingValue("dictation_answer_panel");

  return (
    <SettingSwitchRow
      id="answer-panel"
      title={<Trans>Answer questions in a panel (experimental)</Trans>}
      description={
        assistantName ? (
          <Trans>
            Ask "Hey {assistantName}" a question from any app, such as "Hey{" "}
            {assistantName}, what does this error mean?", and your AI model
            answers in a floating panel instead of typing. The selected text,
            and the clipboard when you let cleanup read it, are sent with the
            question.
          </Trans>
        ) : (
          <Trans>
            Give your assistant a name above, then ask it a question from any
            app; your AI model answers in a floating panel instead of typing.
          </Trans>
        )
      }
      checked={on}
      onChange={setOn}
      disabled={!assistantName && !on}
    />
  );
}
