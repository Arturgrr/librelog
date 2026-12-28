import { LIST_SETTING_KEYS, SETTING_DEFINITIONS } from "./schema.gen";

// The settings are declared in Rust, in crates/settings-core/src/table.rs.
export { SETTING_DEFINITIONS };

export type SettingKey = keyof typeof SETTING_DEFINITIONS;

// Keys marked `synced` persist to the synced_preferences table instead of the
// app_settings table.
export const SYNCED_SETTING_KEYS: ReadonlySet<SettingKey> = new Set(
  (Object.keys(SETTING_DEFINITIONS) as SettingKey[]).filter(
    (key) => "synced" in SETTING_DEFINITIONS[key],
  ),
);

// Keys whose text holds a JSON array; anything else stored reads as unset.
export const JSON_ARRAY_SETTING_KEYS: ReadonlySet<SettingKey> = new Set(
  LIST_SETTING_KEYS,
);

type SettingTypeMap = {
  boolean: boolean;
  number: number;
  string: string;
};

export type SettingValue<K extends SettingKey> =
  SettingTypeMap[(typeof SETTING_DEFINITIONS)[K]["type"]];

export type SettingValues = {
  [K in SettingKey]?: SettingValue<K>;
};
