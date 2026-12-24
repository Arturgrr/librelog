import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

export function DictationClipboardSettings() {
  const mac = platform() === "macos";
  const addCopied = useConfigValue("dictation_add_copied_text");
  const setAddCopied = useSetSettingValue("dictation_add_copied_text");
  const keep = useConfigValue("dictation_keep_on_clipboard");
  const setKeep = useSetSettingValue("dictation_keep_on_clipboard");
  return (
    <div className="flex flex-col gap-6">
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
