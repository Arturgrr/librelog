import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";

import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import { DICTATION_STYLES, dictationStyle } from "~/dictation/refine";
import { useSetSettingValue, useSetSettingValues } from "~/settings/queries";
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
  const emoji = useConfigValue("dictation_spoken_emoji");
  const setEmoji = useSetSettingValue("dictation_spoken_emoji");
  const acronyms = useConfigValue("dictation_spoken_acronyms");
  const setAcronyms = useSetSettingValue("dictation_spoken_acronyms");
  const disfluencies = useConfigValue("dictation_spoken_disfluencies");
  const setDisfluencies = useSetSettingValue("dictation_spoken_disfluencies");
  const trigger = useConfigValue("dictation_symbol_trigger");
  const setTrigger = useSetSettingValue("dictation_symbol_trigger");
  const paragraphs = useConfigValue("dictation_paragraphs");
  const setParagraphs = useSetSettingValue("dictation_paragraphs");
  const codeCommands = useConfigValue("dictation_code_commands");
  const setCodeCommands = useSetSettingValue("dictation_code_commands");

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
            Drops sounds like "um", "uh", "éé", "hã", "eh", "euh", "äh" and
            "ehm" in English, Portuguese, Spanish, French, German and Italian,
            and writes a word you repeat three times in a row ("I I I think")
            once. Real words, such as "é" in "ele é bom", are kept.
          </Trans>
        }
        checked={fillers}
        onChange={setFillers}
      />
      {fillers && <FillerWords />}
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
      <SettingSwitchRow
        id="spoken-emoji"
        title={<Trans>Spoken emoji</Trans>}
        description={
          <Trans>
            Say an emoji's name with the word "emoji", such as "thumbs up emoji"
            or "emoji de joinha", to type 👍. Hearts, fire, rockets, laughing,
            eyes and about 40 more.
          </Trans>
        }
        checked={emoji}
        onChange={setEmoji}
      />
      <SettingSwitchRow
        id="spoken-acronyms"
        title={<Trans>Spelled acronyms</Trans>}
        description={
          <Trans>
            Three or more letters spelled one by one, such as "A P I", are
            written as the acronym: API. Works in any language.
          </Trans>
        }
        checked={acronyms}
        onChange={setAcronyms}
      />
      <SettingSwitchRow
        id="spoken-disfluencies"
        title={<Trans>Clean up what I say</Trans>}
        description={
          <Trans>
            Experimental. Drops repeated words ("I I think"), words cut off and
            restarted, and what you correct out loud ("at 3, no, at 4" becomes
            "at 4"), in English and Portuguese, without AI. It only removes
            words you said, and leaves anything it isn't sure about, such as
            names, numbers and "that that".
          </Trans>
        }
        checked={disfluencies}
        onChange={setDisfluencies}
      />
      <SettingSwitchRow
        id="symbols-after-a-word"
        title={<Trans>Symbols after a trigger word</Trans>}
        description={
          <Trans>
            Say "symbol" ("símbolo" in Portuguese) and then a symbol's name to
            type it, such as "symbol comma", "symbol colon", "symbol open
            bracket" or "símbolo ponto e vírgula": over 50 punctuation marks and
            symbols, joined to the words next to them. Without the trigger word,
            the names stay words.
          </Trans>
        }
        checked={trigger}
        onChange={setTrigger}
      />
      {trigger && <SymbolTriggerSettings />}
      <SettingSwitchRow
        id="paragraphs"
        title={<Trans>Paragraphs</Trans>}
        description={
          <Trans>
            Breaks a long dictation into paragraphs at the end of a sentence,
            about every 45 words. A field of one line gets it on one line.
          </Trans>
        }
        checked={paragraphs}
        onChange={setParagraphs}
      />
      <SettingSwitchRow
        id="code-commands"
        title={<Trans>Slash commands and file mentions</Trans>}
        description={
          <Trans>
            In code editors and terminals, a dictation that starts with "slash"
            and a word types a command, such as "slash compact" for /compact,
            and "at" before a file name with a known extension types a mention,
            such as "at main dot rs" for @main.rs. A mode can turn this on or
            off in its apps.
          </Trans>
        }
        checked={codeCommands}
        onChange={setCodeCommands}
      />
      <DictationStyleSetting />
    </div>
  );
}

function FillerWords() {
  const { t } = useLingui();
  const stored = useConfigValue("dictation_filler_words");
  const setStored = useSetSettingValue("dictation_filler_words");
  const form = useForm({
    defaultValues: { words: stored.join("\n") },
    onSubmit: ({ value }) =>
      setStored(JSON.stringify(lines(value.words, MAX_LIST))),
  });

  return (
    <form.Field name="words">
      {(field) => (
        <label className="border-border flex flex-col gap-2 border-l-2 pl-4 text-sm">
          <span>
            <Trans>Also remove</Trans>
          </span>
          <span className="text-muted-foreground text-xs">
            <Trans>
              Your own hesitations, words or phrases, one per line, removed in
              any language and in any case, such as "tipo" or "you know".
            </Trans>
          </span>
          <Textarea
            value={field.state.value}
            placeholder={t`One word or phrase per line`}
            onChange={(event) => field.handleChange(event.target.value)}
            onBlur={() => {
              field.handleBlur();
              void form.handleSubmit();
            }}
          />
        </label>
      )}
    </form.Field>
  );
}

function SymbolTriggerSettings() {
  const { t } = useLingui();
  const word = useConfigValue("dictation_symbol_trigger_word");
  const custom = useConfigValue("dictation_custom_symbols");
  const setValues = useSetSettingValues();
  const form = useForm({
    defaultValues: { word, symbols: custom.join("\n") },
    onSubmit: ({ value }) =>
      setValues({
        dictation_symbol_trigger_word: value.word.trim(),
        dictation_custom_symbols: JSON.stringify(
          lines(value.symbols, MAX_LIST),
        ),
      }),
  });
  const save = () => void form.handleSubmit();

  return (
    <div className="border-border flex flex-col gap-3 border-l-2 pl-4">
      <form.Field name="word">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>
              <Trans>Trigger word</Trans>
            </span>
            <span className="text-muted-foreground text-xs">
              <Trans>
                Leave it empty to use "symbol" and "símbolo". Your own word
                replaces them.
              </Trans>
            </span>
            <Input
              value={field.state.value}
              placeholder={t`symbol`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                save();
              }}
            />
          </label>
        )}
      </form.Field>
      <form.Field name="symbols">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>
              <Trans>Your own symbols</Trans>
            </span>
            <span className="text-muted-foreground text-xs">
              <Trans>
                One per line, what you say after the trigger word, then "=",
                then what is typed: "smiley = :)" or "arrow = =&gt;". Yours win
                over the built-in names.
              </Trans>
            </span>
            <Textarea
              value={field.state.value}
              placeholder={t`smiley = :)`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                save();
              }}
            />
          </label>
        )}
      </form.Field>
    </div>
  );
}

const MAX_LIST = 200;

function lines(value: string, max: number) {
  return value
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .slice(0, max);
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
