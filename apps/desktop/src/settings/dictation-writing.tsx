import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";

import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * How Chinese is written, punctuation learned from your corrections, and
 * dictations that are commands or choose their mode by voice: each off until
 * turned on.
 */
export function DictationWritingSettings() {
  const { t } = useLingui();
  const script = useConfigValue("dictation_chinese_script");
  const setScript = useSetSettingValue("dictation_chinese_script");
  const spacing = useConfigValue("dictation_chinese_spacing");
  const setSpacing = useSetSettingValue("dictation_chinese_spacing");
  const learn = useConfigValue("dictation_learn_punctuation");
  const setLearn = useSetSettingValue("dictation_learn_punctuation");
  const habits = useConfigValue("dictation_punctuation_habits");
  const setHabits = useSetSettingValue("dictation_punctuation_habits");
  const modeSwitch = useConfigValue("dictation_spoken_mode_switch");
  const setModeSwitch = useSetSettingValue("dictation_spoken_mode_switch");
  const commands = useConfigValue("dictation_voice_commands");
  const setCommands = useSetSettingValue("dictation_voice_commands");

  return (
    <div className="flex flex-col gap-6">
      <SettingRow
        id="chinese-script"
        title={<Trans>Chinese characters</Trans>}
        description={
          <Trans>
            Writes Chinese in Simplified or Traditional characters, whichever
            your speech model heard. Each character is converted on its own, so
            a rare word may need a fix.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={
              script === "simplified" || script === "traditional"
                ? script
                : "off"
            }
            onValueChange={setScript}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="off">{t`As heard`}</SelectItem>
              <SelectItem value="simplified">{t`Simplified`}</SelectItem>
              <SelectItem value="traditional">{t`Traditional`}</SelectItem>
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <SettingSwitchRow
        id="chinese-spacing"
        title={<Trans>Space Chinese from English</Trans>}
        description={
          <Trans>
            Puts a space between Chinese and the English words or numbers you
            say in the same sentence, as in "我用 Python 写".
          </Trans>
        }
        checked={spacing}
        onChange={setSpacing}
      />
      <SettingSwitchRow
        id="learn-punctuation"
        title={<Trans>Learn my punctuation</Trans>}
        description={
          <Trans>
            When you fix only the punctuation of a dictation, such as taking off
            the last period or adding a comma after a word, Librelog notices it.
            After the same fix three times, it punctuates that way for you.
            Fixing it back once forgets it. Works where Librelog can read the
            field.
          </Trans>
        }
        checked={learn}
        onChange={setLearn}
      />
      {habits && (
        <div className="border-border border-l-2 pl-4">
          <Button variant="outline" size="sm" onClick={() => setHabits("")}>
            <Trans>Forget learned punctuation</Trans>
          </Button>
        </div>
      )}
      <SettingSwitchRow
        id="spoken-mode-switch"
        title={<Trans>Choose a mode by voice</Trans>}
        description={
          <Trans>
            Start a dictation with a mode's spoken word, such as "email, …", to
            use that mode for it. Set each mode's word in Modes.
          </Trans>
        }
        checked={modeSwitch}
        onChange={setModeSwitch}
      />
      <SettingSwitchRow
        id="voice-commands"
        title={<Trans>Voice commands</Trans>}
        description={
          <Trans>
            Start a dictation with the command word to control the computer
            instead of typing: "command, open Firefox" (asks first), "command,
            scroll down", "scroll up" or "go back". In Portuguese, "comando,
            abrir …", "rolar para baixo", "rolar para cima" or "voltar".
          </Trans>
        }
        checked={commands}
        onChange={setCommands}
      />
      {commands && <CommandWord />}
    </div>
  );
}

function CommandWord() {
  const { t } = useLingui();
  const word = useConfigValue("dictation_voice_command_word");
  const setWord = useSetSettingValue("dictation_voice_command_word");
  const form = useForm({
    defaultValues: { word },
    onSubmit: ({ value }) => setWord(value.word.trim()),
  });
  return (
    <div className="border-border border-l-2 pl-4">
      <form.Field name="word">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>
              <Trans>Command word</Trans>
            </span>
            <span className="text-muted-foreground text-xs">
              <Trans>
                Leave it empty to use "command" and "comando". Pick a word you
                won't start ordinary dictations with.
              </Trans>
            </span>
            <Input
              value={field.state.value}
              placeholder={t`command`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                void form.handleSubmit();
              }}
            />
          </label>
        )}
      </form.Field>
    </div>
  );
}
