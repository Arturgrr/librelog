import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { ShortcutSettingRow } from "~/settings/dictation-shortcut-extra";
import { setSettingValue } from "~/settings/queries";
import { SETTING_DEFINITIONS } from "~/settings/schema";
import { parseInAppShortcut } from "~/shared/command-palette/shortcut";
import { useConfigValue } from "~/shared/config";

/**
 * The shortcut that opens the command palette while Librelog is in front.
 * It works only inside the app, so it can't clash with other apps.
 */
export function CommandPaletteShortcutSetting() {
  const { t } = useLingui();
  const shortcut = useConfigValue("command_palette_shortcut");
  const fallback = SETTING_DEFINITIONS.command_palette_shortcut.default;
  const mod = platform() === "macos" ? "metaKey" : "ctrlKey";

  return (
    <ShortcutSettingRow
      id="command-palette-shortcut"
      title={<Trans>Command palette shortcut</Trans>}
      description={
        <Trans>
          Opens a list of everything Librelog can do, such as starting a
          meeting, changing a shortcut or opening a settings page, while
          Librelog is the app in front.
        </Trans>
      }
      value={shortcut}
      emptyLabel={<Trans>Add shortcut</Trans>}
      captureLabel={t`New command palette shortcut`}
      validate={async (value) => {
        const parsed = parseInAppShortcut(value);
        if (!parsed || parsed.flags.size === 0)
          return t`Use a key with a modifier, such as ⌘ or Ctrl.`;
        if (
          parsed.flags.size === 1 &&
          parsed.flags.has(mod) &&
          (parsed.code === "KeyK" || parsed.code === "KeyJ")
        )
          return t`Librelog already uses this shortcut. Choose another one.`;
        return null;
      }}
      save={(value) => setSettingValue("command_palette_shortcut", value)}
      reset={
        shortcut
          ? { label: <Trans>Turn off</Trans>, value: "" }
          : { label: <Trans>Use the default</Trans>, value: fallback }
      }
    />
  );
}
