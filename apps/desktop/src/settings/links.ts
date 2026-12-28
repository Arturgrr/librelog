import { create } from "zustand";

import {
  commands as deeplink2Commands,
  type SettingsSearch,
} from "@anlg/plugin-deeplink2";
import { commands as windowsCommands } from "@anlg/plugin-windows";

import {
  settingPlace,
  SETTINGS_INDEX,
  type SettingId,
} from "~/settings/search-index";
import { type SettingsTab, type TabInput, useTabs } from "~/store/zustand/tabs";

const settings = (tab: SettingsTab, section?: string): TabInput => ({
  type: "settings",
  state: { tab, section: section ?? null },
});

export function openSettingsPage(tab: SettingsTab, section?: string) {
  useTabs.getState().openNew(settings(tab, section));
}

/** The page each `librelog://settings/<page>` link opens. */
export const SETTINGS_LINK_PAGES: Record<string, TabInput> = {
  app: settings("app"),
  general: settings("app"),
  "release-notes": settings("app"),
  appearance: settings("appearance"),
  notifications: settings("notifications"),
  shortcuts: settings("shortcuts"),
  transcription: settings("transcription"),
  intelligence: settings("intelligence"),
  "other-models": settings("other-models"),
  notes: settings("notes"),
  meetings: settings("notes"),
  dictation: settings("dictation"),
  "dictation-history": settings("dictation", "history"),
  annotate: settings("annotate"),
  captures: settings("capture"),
  screenshots: settings("capture"),
  "screen-memory": settings("capture", "memory"),
  assistant: settings("assistant"),
  dictionary: settings("dictionary"),
  integrations: settings("integrations"),
  developers: settings("integrations"),
  labs: settings("labs"),
  privacy: settings("privacy"),
  permissions: settings("privacy", "permissions"),
  diagnostics: settings("diagnostics"),
  recovery: settings("diagnostics", "recovery"),
  insights: { type: "insights" },
  folders: { type: "folders" },
  tasks: { type: "tasks" },
  "coding-agent": { type: "coding_agent" },
  contacts: { type: "contacts" },
  templates: { type: "templates" },
  "note-types": { type: "templates" },
  automations: { type: "automations" },
  trash: { type: "trash" },
};

/** Settings that had another name when tags were not folders yet. */
const RENAMED_SETTINGS: Record<string, SettingId> = {
  "suggest-tags": "suggest-folders",
  "suggest-folder": "suggest-folders",
  "suggest-new-tags": "suggest-new-folders",
  "accept-suggested-tags": "accept-suggested-folders",
  "tag-captures-and-dictations": "folders-of-captures-and-dictations",
};

const currentSetting = (setting: string | null) =>
  setting ? (RENAMED_SETTINGS[setting] ?? setting) : null;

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

/**
 * Where a link leads. The setting it names knows its page and section, so a
 * link written before the setting moved still finds it; an unknown page opens
 * General, as an unknown setting highlights nothing.
 */
export function settingsLinkDestination({
  page,
  setting: named,
}: SettingsSearch): TabInput {
  const setting = currentSetting(named);
  const place =
    setting && setting in SETTINGS_INDEX
      ? settingPlace(setting as SettingId)
      : null;
  if (place) return settings(place.tab, place.section);
  return SETTINGS_LINK_PAGES[page] ?? settings("app");
}

/** Opens the settings link that started or reached the app, if one waits. */
export async function takeSettingsLink() {
  const result = await deeplink2Commands.takePendingSettingsLink();
  if (result.status === "error" || !result.data) return;
  const search = result.data;
  await windowsCommands.windowShow({ type: "main" });
  useTabs.getState().openNew(settingsLinkDestination(search));
  revealSetting(currentSetting(search.setting));
}
