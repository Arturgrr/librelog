import { Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { DICTATION_STYLES, dictationStyle } from "~/dictation/refine";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * Spoken commands applied on this computer without an AI model, each off until
 * turned on: a phrase like "new line" can also be meant as words.
 */
export function DictationSpokenSettings() {
  const fillers = useConfigValue("dictation_remove_fillers");
  const setFillers = useSetSettingValue("dictation_remove_fillers");
  const formatting = useConfigValue("dictation_spoken_formatting");
  const setFormatting = useSetSettingValue("dictation_spoken_formatting");
  const symbols = useConfigValue("dictation_spoken_symbols");
  const setSymbols = useSetSettingValue("dictation_spoken_symbols");

  return (
    <div className="flex flex-col gap-6">
      <div>
        <h3 className="mb-1 text-sm font-medium">
          <Trans>Spoken commands</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Applied instantly on this computer, without AI, when you dictate in
            English or Portuguese.
          </Trans>
        </p>
      </div>
      <SettingSwitchRow
        id="remove-hesitations"
        title={<Trans>Remove hesitations</Trans>}
        description={
          <Trans>
            Drops sounds like "um", "uh", "éé" and "hã" from what you dictate.
            Real words, such as "é" in "ele é bom", are kept.
          </Trans>
        }
        checked={fillers}
        onChange={setFillers}
      />
      <SettingSwitchRow
        id="spoken-formatting"
        title={<Trans>Spoken formatting</Trans>}
        description={
          <Trans>
            Say "new line", "new paragraph", "open quote" … "close quote" or
            "open parenthesis" … "close parenthesis" ("nova linha", "novo
            parágrafo", "abre aspas" … "fecha aspas", "abre parênteses" … "fecha
            parênteses") to type them.
          </Trans>
        }
        checked={formatting}
        onChange={setFormatting}
      />
      <SettingSwitchRow
        id="spoken-symbols"
        title={<Trans>Spoken symbols</Trans>}
        description={
          <Trans>
            Say "at sign" or "arroba" for @, "hashtag" for #, "underline" in
            Portuguese for _, and "dot com" or "ponto com" for .com, joined to
            the words next to them.
          </Trans>
        }
        checked={symbols}
        onChange={setSymbols}
      />
      <DictationStyleSetting />
    </div>
  );
}

function DictationStyleSetting() {
  const { t } = useLingui();
  const style = dictationStyle(useConfigValue("dictation_style"));
  const setStyle = useSetSettingValue("dictation_style");
  const labels = {
    literal: t`Literal`,
    polished: t`Polished`,
    casual: t`Casual`,
    notes: t`Notes`,
  };

  return (
    <SettingRow
      id="writing-style"
      title={<Trans>Writing style</Trans>}
      description={
        <Trans>
          How each dictation is written, after any AI cleanup or rewrite.
          Literal keeps your words as they are. Polished capitalizes sentences,
          ends them with a period and writes out "gonna" or "pra". Casual starts
          sentences in lowercase and drops the last period of a short message.
          Notes writes short lines, and a list when you say several sentences.
          Polished, Casual and Notes also drop hesitations. Rules for English or
          Portuguese apply only when you dictate in just one of them.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select value={style} onValueChange={setStyle}>
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {DICTATION_STYLES.map((option) => (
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
