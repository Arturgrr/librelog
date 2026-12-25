import type { ReactNode } from "react";

import { setSettingValue } from "~/settings/queries";
import type { SETTING_DEFINITIONS, SettingKey } from "~/settings/schema";
import type { SettingId } from "~/settings/search-index";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { managedValue } from "~/shared/managed-policy";

type SwitchKey = {
  [K in SettingKey]: (typeof SETTING_DEFINITIONS)[K]["type"] extends "boolean"
    ? K
    : never;
}[SettingKey];

/** A switch for a setting that is only on or off. */
export function SettingToggle({
  setting,
  id,
  title,
  description,
  disabled,
}: {
  setting: SwitchKey;
  id?: SettingId;
  title: ReactNode;
  description?: ReactNode;
  disabled?: boolean;
}) {
  const checked = useConfigValue(setting) === true;
  return (
    <SettingSwitchRow
      id={id}
      title={title}
      description={description}
      checked={checked}
      disabled={disabled}
      managed={managedValue(setting) !== undefined || undefined}
      onChange={(on) =>
        void setSettingValue(setting, on as never).catch((error) =>
          console.error(`[settings] failed to update ${setting}`, error),
        )
      }
    />
  );
}
