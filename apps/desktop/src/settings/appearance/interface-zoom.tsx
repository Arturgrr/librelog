import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import {
  normalizeZoomFactor,
  setInterfaceZoom,
  ZOOM_STEPS,
} from "~/shared/zoom";

export function InterfaceZoomSettings() {
  const { i18n } = useLingui();
  const factor = normalizeZoomFactor(useConfigValue("zoom_factor"));
  const mod = platform() === "macos" ? "⌘" : "Ctrl";
  const percent = (value: number) =>
    i18n.number(value, { style: "percent", maximumFractionDigits: 0 });

  return (
    <SettingRow
      id="interface-size"
      title={<Trans>Interface size</Trans>}
      description={
        <Trans>
          Makes text and controls larger or smaller in the main window and note
          windows. {mod} + and {mod} − change it, {mod} 0 resets it.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={String(factor)}
          onValueChange={(value) => setInterfaceZoom(Number(value))}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue>{percent(factor)}</SelectValue>
          </SelectTrigger>
          <SelectContent>
            {ZOOM_STEPS.map((step) => (
              <SelectItem key={step} value={String(step)}>
                {percent(step)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}
