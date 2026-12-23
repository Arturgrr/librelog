import { create } from "zustand";

import {
  commands as deeplink2Commands,
  type SettingsSearch,
} from "@anlg/plugin-deeplink2";
import { commands as windowsCommands } from "@anlg/plugin-windows";

import { type SettingsTab, type TabInput, useTabs } from "~/store/zustand/tabs";

const settings = (tab: SettingsTab): TabInput => ({
  type: "settings",
  state: { tab },
});

/** The page each `librelog://settings/<page>` link opens. */
export const SETTINGS_LINK_PAGES: Record<string, TabInput> = {
  app: settings("app"),
  general: settings("app"),
  insights: settings("insights"),
  appearance: settings("appearance"),
  notifications: settings("notifications"),
  "release-notes": settings("release-notes"),
  transcription: settings("transcription"),
  dictation: settings("dictation"),
  "dictation-history": settings("dictation-history"),
  annotate: settings("annotate"),
  screenshots: settings("capture"),
  "screen-memory": settings("screen-memory"),
  intelligence: settings("intelligence"),
  assistant: settings("assistant"),
  dictionary: settings("dictionary"),
  meetings: settings("meetings"),
  folders: { type: "folders" },
  tasks: { type: "tasks" },
  "coding-agent": { type: "coding_agent" },
  contacts: { type: "contacts" },
  templates: { type: "templates" },
  automations: { type: "automations" },
  "note-types": settings("note-types"),
  recovery: settings("recovery"),
  diagnostics: settings("diagnostics"),
  trash: settings("trash"),
  privacy: settings("privacy"),
  permissions: settings("permissions"),
  developers: settings("developers"),
  servers: settings("servers"),
  cloud: settings("cloud"),
  spaces: settings("spaces"),
  links: settings("links"),
  agents: settings("agents"),
  encryption: settings("encryption"),
  integrations: settings("integrations"),
};

/**
 * The setting a settings page scrolls to and highlights once it shows it;
 * with `record`, a shortcut row's recorder starts listening too.
 */
export const useSettingTarget = create<{
  target: string | null;
  record: boolean;
}>(() => ({ target: null, record: false }));

export function revealSetting(
  id: string | null,
  { record = false }: { record?: boolean } = {},
) {
  useSettingTarget.setState({ target: id, record: id !== null && record });
}

/** An unknown page opens General, as an unknown setting highlights nothing. */
export function settingsLinkDestination({ page }: SettingsSearch): TabInput {
  return SETTINGS_LINK_PAGES[page] ?? settings("app");
}

/** Opens the settings link that started or reached the app, if one waits. */
export async function takeSettingsLink() {
  const result = await deeplink2Commands.takePendingSettingsLink();
  if (result.status === "error" || !result.data) return;
  const search = result.data;
  await windowsCommands.windowShow({ type: "main" });
  useTabs.getState().openNew(settingsLinkDestination(search));
  revealSetting(search.setting);
}
