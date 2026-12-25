import { afterEach, describe, expect, it, vi } from "vitest";

const managedFeatures = vi.hoisted(() => vi.fn<() => Promise<string[]>>());
vi.mock("~/types/tauri.gen", () => ({ commands: { managedFeatures } }));

import {
  initializeManagedPolicy,
  isManaged,
  isManagedRow,
  managedValue,
} from "./managed-policy";

import { EXPERIMENTS } from "~/settings/labs/experiments";
import features from "~/settings/managed-features.json";
import { parseSettingRows } from "~/settings/queries";
import { SETTING_DEFINITIONS } from "~/settings/schema";
import { SETTINGS_INDEX } from "~/settings/search-index";

const manage = (...ids: string[]) => {
  managedFeatures.mockResolvedValue(ids);
  return initializeManagedPolicy();
};

afterEach(() => manage());

describe("managed policy", () => {
  it("locks nothing on a computer nobody manages", async () => {
    await manage();
    expect(isManaged("labs")).toBe(false);
    expect(managedValue("dictation_cleanup")).toBeUndefined();
  });

  it("reads a locked setting as off, whatever the person chose", async () => {
    await manage("ai_rewriting", "unknown");
    const rows = [
      { id: "dictation_cleanup", value_json: "true" },
      { id: "dictation_enabled", value_json: "true" },
    ];
    expect(parseSettingRows(rows).values).toMatchObject({
      dictation_cleanup: false,
      dictation_enabled: true,
    });
    expect(isManagedRow("clean-up-with-ai")).toBe(true);
    expect(isManagedRow("enable-dictation")).toBe(false);

    await manage();
    expect(parseSettingRows(rows).values.dictation_cleanup).toBe(true);
  });

  it("names only settings and rows that exist", () => {
    for (const { settings, rows } of Object.values(features)) {
      for (const [key, value] of Object.entries(settings)) {
        const definition =
          SETTING_DEFINITIONS[key as keyof typeof SETTING_DEFINITIONS];
        expect(definition?.type, key).toBe(typeof value);
      }
      for (const row of rows) expect(SETTINGS_INDEX).toHaveProperty([row]);
    }
  });

  it("locks every experiment in Labs", () => {
    for (const { setting } of EXPERIMENTS) {
      expect(features.labs.settings).toHaveProperty(setting, false);
      expect(SETTING_DEFINITIONS[setting].default).toBe(false);
    }
  });
});
