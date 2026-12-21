import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";
import { useId } from "react";

import { commands as shortcutCommands } from "@anlg/plugin-shortcut";
import { Button } from "@anlg/ui/components/ui/button";
import { Switch } from "@anlg/ui/components/ui/switch";

import { DesktopShortcutsNote } from "./desktop-shortcuts";
import {
  ShortcutCapture,
  ShortcutCaptureHint,
  ShortcutKeys,
  shortcutKeys,
  useKeyLabel,
  useShortcutRecorder,
} from "./dictation-shortcut";

import { useAnnotateShortcuts } from "~/annotate/system";
import { useCaptureShortcuts } from "~/capture/system";
import { usePasteLastStatus } from "~/dictation/paste-last";
import { useDictationPresetShortcut } from "~/dictation/presets";
import {
  useGivingWayShortcuts,
  useTakenDictationShortcuts,
} from "~/dictation/shortcut-modes";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { setSettingValue, useSetSettingValue } from "~/settings/queries";
import { SettingRow, SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

export function DictationPasteLastSettings() {
  const { t } = useLingui();
  const mac = platform() === "macos";
  const label = useKeyLabel();
  const hintId = useId();
  const enabled = useConfigValue("dictation_paste_last_enabled");
  const setEnabled = useSetSettingValue("dictation_paste_last_enabled");
  const shortcut = useConfigValue("dictation_paste_last_shortcut");
  const dictationShortcuts = useTakenDictationShortcuts();
  const annotateShortcuts = useAnnotateShortcuts();
  const captureShortcuts = useCaptureShortcuts();
  const presetShortcut = useDictationPresetShortcut();
  const givingWay = useGivingWayShortcuts();
  const addCopied = useConfigValue("dictation_add_copied_text");
  const setAddCopied = useSetSettingValue("dictation_add_copied_text");
  const keep = useConfigValue("dictation_keep_on_clipboard");
  const setKeep = useSetSettingValue("dictation_keep_on_clipboard");
  const registrationError = usePasteLastStatus((state) => state.error);
  const recorder = useShortcutRecorder<"paste-last">({
    validate: async (value) => {
      const result = await shortcutCommands.validatePasteLast(
        value,
        dictationShortcuts,
        annotateShortcuts,
        captureShortcuts,
        presetShortcut,
        givingWay,
      );
      return result.status === "error"
        ? localizeExternalMessage(result.error)
        : null;
    },
    persist: (value) => setSettingValue("dictation_paste_last_shortcut", value),
  });
  const parts = shortcutKeys(shortcut);
  const keys = parts.map(label).join(" ");
  const error = recorder.error?.message ?? registrationError;

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-3">
        <SettingRow
          id="paste-last-shortcut"
          title={<Trans>Paste last dictation shortcut</Trans>}
          description={
            mac ? (
              <Trans>
                Paste your last dictation into the focused app again. It's also
                in the menu bar icon's menu.
              </Trans>
            ) : (
              <Trans>
                Paste your last dictation into the focused app again.
              </Trans>
            )
          }
          controlWidth="content"
        >
          {(labelProps) => (
            <div className="flex items-center gap-3">
              {enabled &&
                (recorder.editing !== null ? (
                  <ShortcutCapture
                    label={t`New paste last dictation shortcut`}
                    doubleTap={false}
                    describedBy={hintId}
                    busy={recorder.saving}
                    onInput={recorder.input}
                    onConfirm={(value) => recorder.save(value, "paste-last")}
                    onCancel={recorder.finish}
                  />
                ) : (
                  <Button
                    type="button"
                    variant="outline"
                    aria-label={t`Change shortcut ${keys}`}
                    disabled={recorder.saving}
                    data-shortcut-record
                    onClick={() => recorder.start("paste-last")}
                  >
                    <ShortcutKeys keys={parts} />
                  </Button>
                ))}
              <Switch
                {...labelProps}
                checked={enabled}
                onCheckedChange={setEnabled}
              />
            </div>
          )}
        </SettingRow>
        {enabled && <DesktopShortcutsNote shortcuts={[shortcut]} />}
        {recorder.editing !== null && (
          <ShortcutCaptureHint id={hintId} doubleTap={false} />
        )}
        {enabled && error && (
          <p role="alert" className="text-destructive text-sm">
            {error}
          </p>
        )}
      </div>
      <SettingSwitchRow
        id="add-copied-text"
        title={<Trans>Add text copied while dictating</Trans>}
        description={
          <Trans>
            Text you copy while a dictation records, like a link or a quote, is
            added after your words. Off by default; what was on the clipboard
            before you started is never added.
          </Trans>
        }
        checked={addCopied}
        onChange={setAddCopied}
      />
      <SettingSwitchRow
        id="keep-last-on-clipboard"
        title={<Trans>Keep last dictation on the clipboard</Trans>}
        description={
          mac ? (
            <Trans>
              Paste it anywhere with ⌘V, without a shortcut. It replaces what
              was on the clipboard.
            </Trans>
          ) : (
            <Trans>
              Paste it anywhere with Ctrl+V, without a shortcut. It replaces
              what was on the clipboard.
            </Trans>
          )
        }
        checked={keep}
        onChange={setKeep}
      />
    </div>
  );
}
