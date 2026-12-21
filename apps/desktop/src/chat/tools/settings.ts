import { tool } from "ai";
import { z } from "zod";
import { create } from "zustand";

import {
  AGENT_EDITABLE_SETTINGS,
  checkAgentSettingValue,
} from "~/settings/agent-editable";
import { getStoredSettingValues, setSettingValue } from "~/settings/queries";
import type { SettingKey } from "~/settings/schema";

type PendingSettingChange = { resolve: (approved: boolean) => void };

/** Changes the chat proposed, waiting for the person to apply or cancel. */
export const usePendingSettingChanges = create<{
  changes: Map<string, PendingSettingChange>;
  add: (id: string, change: PendingSettingChange) => void;
  resolve: (id: string, approved: boolean) => void;
}>((set, get) => ({
  changes: new Map(),
  add: (id, change) =>
    set((state) => ({ changes: new Map(state.changes).set(id, change) })),
  resolve: (id, approved) => {
    get().changes.get(id)?.resolve(approved);
    set((state) => {
      const changes = new Map(state.changes);
      changes.delete(id);
      return { changes };
    });
  },
}));

export const buildGetSettingsTool = () =>
  tool({
    description:
      "List the app settings change_setting can change, with each one's current value, type and allowed values.",
    inputSchema: z.object({}),
    execute: async () => {
      const { values, hasValues } = await getStoredSettingValues();
      return {
        settings: AGENT_EDITABLE_SETTINGS.map((setting) => ({
          ...setting,
          value: hasValues.has(setting.key)
            ? values[setting.key]
            : setting.default,
        })),
      };
    },
  });

export const buildChangeSettingTool = () =>
  tool({
    description:
      "Change one app setting, after the user confirms it in the chat. Only call this when the user asks to change a setting; call get_settings first for the key and allowed values.",
    inputSchema: z.object({
      key: z.string().min(1).max(64),
      value: z.union([z.boolean(), z.number(), z.string().max(64)]),
    }),
    execute: async (
      params: { key: string; value: boolean | number | string },
      { toolCallId },
    ) => {
      const check = checkAgentSettingValue(params.key, params.value);
      if (!check.ok) return { status: "error", message: check.message };
      const key = check.setting.key as SettingKey;
      const { values, hasValues } = await getStoredSettingValues();
      const previous = hasValues.has(key) ? values[key] : check.setting.default;
      if (previous === check.value) {
        return { status: "unchanged", key, value: check.value };
      }
      const approved = await new Promise<boolean>((resolve) =>
        usePendingSettingChanges.getState().add(toolCallId, { resolve }),
      );
      if (!approved) return { status: "declined", key };
      await setSettingValue(key, check.value as never);
      return { status: "applied", key, previous, value: check.value };
    },
  });
