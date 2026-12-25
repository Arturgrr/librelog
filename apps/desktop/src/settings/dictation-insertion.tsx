import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { platform } from "@tauri-apps/plugin-os";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import {
  INSERT_METHODS,
  normalizeInsertMethod,
} from "~/dictation/insertion-options";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

const MAX_APPS = 200;
const SHIFT_ENTER_MODES = ["off", "all", "apps"] as const;
// macOS pastes with Command-V whichever paste keys are chosen.
const MAC_METHODS = new Set(["auto", "controlV", "type", "keys"]);

/** How dictated text goes into the focused app. */
export function DictationInsertionSettings() {
  const { t } = useLingui();
  const mac = platform() === "macos";
  const method = normalizeInsertMethod(
    useConfigValue("dictation_insert_method"),
  );
  const setMethod = useSetSettingValue("dictation_insert_method");
  const typeInTerminals = useConfigValue("dictation_type_in_terminals");
  const setTypeInTerminals = useSetSettingValue("dictation_type_in_terminals");
  const copyWithoutField = useConfigValue("dictation_copy_without_field");
  const setCopyWithoutField = useSetSettingValue(
    "dictation_copy_without_field",
  );
  const storedShiftEnter = useConfigValue("dictation_shift_enter");
  const shiftEnter =
    SHIFT_ENTER_MODES.find((mode) => mode === storedShiftEnter) ?? "off";
  const setShiftEnter = useSetSettingValue("dictation_shift_enter");
  const methods = INSERT_METHODS.filter(
    (option) => !mac || MAC_METHODS.has(option),
  );
  const methodLabels = {
    auto: t`Automatic`,
    controlV: mac ? t`Clipboard and Command+V` : t`Clipboard and Control+V`,
    controlShiftV: t`Clipboard and Control+Shift+V`,
    shiftInsert: t`Clipboard and Shift+Insert`,
    type: t`Typing the text`,
    keys: t`Typing keys (remote desktop)`,
  };
  const shiftEnterLabels = {
    off: t`Off`,
    all: t`In every app`,
    apps: t`Only in these apps`,
  };

  return (
    <div className="flex flex-col gap-6">
      <SettingRow
        id="insert-method"
        title={<Trans>Insert text by</Trans>}
        description={
          method === "keys" ? (
            <Trans>
              Presses the keys of your keyboard layout one by one, for remote
              desktops and virtual machines that pass on keys but not typed
              text.
            </Trans>
          ) : method === "type" ? (
            <Trans>
              Types the text without using the clipboard. Slower for long
              dictations.
            </Trans>
          ) : method === "auto" ? (
            <Trans>
              Each app gets text the way it takes it best. Choose another way if
              an app or terminal doesn't take your dictations.
            </Trans>
          ) : (
            <Trans>
              Puts the dictation on the clipboard and presses these keys in
              every app, then puts back what was on the clipboard.
            </Trans>
          )
        }
      >
        {(labelProps) => (
          <Select value={method} onValueChange={setMethod}>
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {methods.map((option) => (
                <SelectItem key={option} value={option}>
                  {methodLabels[option]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {method === "auto" && (
        <SettingSwitchRow
          id="type-in-terminals"
          title={<Trans>Type into terminals</Trans>}
          description={
            <Trans>
              Types long dictations into terminals a little at a time instead of
              pasting them, so coding agents such as Claude Code and Codex show
              your words instead of a pasted-text placeholder. A dictation with
              line breaks is still pasted, unless new lines are Shift+Enter in
              that terminal.
            </Trans>
          }
          checked={typeInTerminals}
          onChange={setTypeInTerminals}
        />
      )}
      <SettingSwitchRow
        id="copy-without-field"
        title={<Trans>Copy when there is no text field</Trans>}
        description={
          <Trans>
            When you finish without a text field selected, puts the dictation on
            the clipboard and says so beside the indicator. If Librelog can't
            tell, it inserts the text as usual.
          </Trans>
        }
        checked={copyWithoutField}
        onChange={setCopyWithoutField}
      />
      <SettingRow
        id="shift-enter"
        title={<Trans>New lines as Shift+Enter</Trans>}
        description={
          <Trans>
            Presses Shift+Enter for each line break, so a chat or coding agent
            doesn't send your message halfway through.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select value={shiftEnter} onValueChange={setShiftEnter}>
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {SHIFT_ENTER_MODES.map((option) => (
                <SelectItem key={option} value={option}>
                  {shiftEnterLabels[option]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {shiftEnter === "apps" && (
        <AppList
          settingKey="dictation_shift_enter_apps"
          label={<Trans>Shift+Enter in these apps</Trans>}
          empty={
            <Trans>Line breaks stay as they are until you list an app.</Trans>
          }
        />
      )}
    </div>
  );
}

/** A textarea of app names or bundle ids, one per line, saved as a JSON list. */
export function AppList({
  settingKey,
  label,
  empty,
  placeholder,
}: {
  settingKey: "dictation_shift_enter_apps" | "dictation_history_excluded_apps";
  label: React.ReactNode;
  empty?: React.ReactNode;
  placeholder?: string;
}) {
  const { t } = useLingui();
  const stored = useConfigValue(settingKey);
  const setStored = useSetSettingValue(settingKey);
  const form = useForm({
    defaultValues: { apps: stored.join("\n") },
    onSubmit: ({ value }) => {
      const apps = value.apps
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean)
        .slice(0, MAX_APPS);
      setStored(JSON.stringify(apps));
    },
  });
  const save = () => void form.handleSubmit();

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        save();
      }}
    >
      <form.Field name="apps">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>{label}</span>
            <Textarea
              value={field.state.value}
              placeholder={
                placeholder ??
                (platform() === "macos"
                  ? t`One app name or bundle ID per line`
                  : t`One app or program name per line, like Slack or code`)
              }
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                save();
              }}
            />
            {stored.length === 0 && empty && (
              <span className="text-muted-foreground text-xs">{empty}</span>
            )}
          </label>
        )}
      </form.Field>
    </form>
  );
}
