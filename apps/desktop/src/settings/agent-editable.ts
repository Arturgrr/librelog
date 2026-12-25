import editable from "./agent-editable.json";
import type { SettingKey } from "./schema";

import { managedValue } from "~/shared/managed-policy";

/**
 * A setting the chat and the CLI (`librelog settings`) may change. The same
 * JSON is compiled into the CLI, so both validate a value the same way.
 * Settings that delete data, run commands, open the network or hold the
 * user's own words are left out on purpose.
 */
export type AgentEditableSetting = {
  key: SettingKey;
  type: "boolean" | "number" | "string";
  description: string;
  /** The schema's default, which the CLI shows for a setting nobody set. */
  default: boolean | number | string;
  options?: string[];
  min?: number;
  max?: number;
  integer?: boolean;
  /** Stored in synced_preferences rather than app_settings. */
  synced?: boolean;
};

export const AGENT_EDITABLE_SETTINGS =
  editable as unknown as readonly AgentEditableSetting[];

export function findAgentEditableSetting(
  key: string,
): AgentEditableSetting | undefined {
  return AGENT_EDITABLE_SETTINGS.find((setting) => setting.key === key);
}

export type AgentSettingCheck =
  | {
      ok: true;
      setting: AgentEditableSetting;
      value: boolean | number | string;
    }
  | { ok: false; message: string };

/**
 * Accepts the value as the setting's type, or as text the way a person
 * types it on the command line ("true", "0.5").
 */
export function checkAgentSettingValue(
  key: string,
  raw: unknown,
): AgentSettingCheck {
  const setting = findAgentEditableSetting(key);
  if (!setting) {
    return {
      ok: false,
      message: `"${key}" can't be changed from the chat. Settings that can: ${AGENT_EDITABLE_SETTINGS.map((entry) => entry.key).join(", ")}.`,
    };
  }
  if (managedValue(setting.key) !== undefined) {
    return {
      ok: false,
      message: `"${key}" is managed by the person's organization and can't be changed.`,
    };
  }
  const text = typeof raw === "string" ? raw.trim() : null;
  switch (setting.type) {
    case "boolean": {
      const value =
        typeof raw === "boolean"
          ? raw
          : text === "true"
            ? true
            : text === "false"
              ? false
              : null;
      return value === null
        ? { ok: false, message: `${key} takes true or false.` }
        : { ok: true, setting, value };
    }
    case "number": {
      const value =
        typeof raw === "number" ? raw : text ? Number(text) : Number.NaN;
      const min = setting.min ?? Number.NEGATIVE_INFINITY;
      const max = setting.max ?? Number.POSITIVE_INFINITY;
      if (
        !Number.isFinite(value) ||
        value < min ||
        value > max ||
        (setting.integer && !Number.isInteger(value))
      ) {
        return {
          ok: false,
          message: `${key} takes ${setting.integer ? "a whole number" : "a number"} from ${setting.min} to ${setting.max}.`,
        };
      }
      return { ok: true, setting, value };
    }
    case "string": {
      const value = text ?? "";
      return setting.options?.includes(value)
        ? { ok: true, setting, value }
        : {
            ok: false,
            message: `${key} takes one of: ${(setting.options ?? []).join(", ")}.`,
          };
    }
  }
}
