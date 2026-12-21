import { describe, expect, it } from "vitest";

import {
  AGENT_EDITABLE_SETTINGS,
  checkAgentSettingValue,
} from "./agent-editable";
import { SETTING_DEFINITIONS, SYNCED_SETTING_KEYS } from "./schema";

describe("agent-editable settings", () => {
  it("names settings the app has, with their type and a valid default", () => {
    for (const setting of AGENT_EDITABLE_SETTINGS) {
      const definition = SETTING_DEFINITIONS[setting.key];
      expect(definition, setting.key).toBeDefined();
      expect(setting.type, setting.key).toBe(definition.type);
      // The CLI picks the table from this flag.
      expect(setting.synced ?? false, setting.key).toBe(
        SYNCED_SETTING_KEYS.has(setting.key),
      );
      expect(setting.default, setting.key).toBe(
        "default" in definition ? definition.default : undefined,
      );
      expect(
        checkAgentSettingValue(setting.key, setting.default).ok,
        setting.key,
      ).toBe(true);
    }
  });

  it("reads values as typed or as command-line text", () => {
    expect(checkAgentSettingValue("auto_summary", "false")).toMatchObject({
      ok: true,
      value: false,
    });
    expect(
      checkAgentSettingValue("dictation_sound_volume", "40"),
    ).toMatchObject({ ok: true, value: 40 });
    expect(checkAgentSettingValue("theme", "dark")).toMatchObject({
      ok: true,
      value: "dark",
    });
  });

  it("refuses unknown keys and values out of range", () => {
    expect(checkAgentSettingValue("hook_after_meeting", "rm").ok).toBe(false);
    expect(checkAgentSettingValue("auto_summary", "yes").ok).toBe(false);
    expect(checkAgentSettingValue("dictation_sound_volume", 101).ok).toBe(
      false,
    );
    expect(checkAgentSettingValue("dictation_sound_volume", 4.5).ok).toBe(
      false,
    );
    expect(checkAgentSettingValue("theme", "blue").ok).toBe(false);
  });
});
