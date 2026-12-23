import type { MessageDescriptor } from "@lingui/core";
import { useLingui } from "@lingui/react/macro";

import {
  ChatCircle,
  Key,
  Microphone,
  Plus,
  BookOpenText,
  RadioButton,
  Stethoscope,
  GearSix,
  type Icon,
} from "@anlg/ui/components/icons";

import { openHelpChat } from "~/chat/help/open";
import { useDictationStatus } from "~/dictation/state";
import { openSettingsPage, revealSetting } from "~/settings/links";
import { setSettingValue } from "~/settings/queries";
import type { SettingKey } from "~/settings/schema";
import {
  type SettingId,
  settingPlace,
  SETTINGS_INDEX,
  shortcutSettings,
} from "~/settings/search-index";
import { useConfigValues } from "~/shared/config";
import { openNewNote, openNewNoteAndListen } from "~/shared/useNewNote";
import { useSettingsNavGroups } from "~/sidebar/settings-nav-groups";
import { listenerStore } from "~/store/zustand/listener/instance";
import { useTabs } from "~/store/zustand/tabs";
import { useListener } from "~/stt/contexts";

export type CommandAction = {
  id: string;
  label: string;
  /** Other words the action is found by, beside its label. */
  keywords: string;
  icon: Icon;
  hint: string | null;
  run: () => void;
};

// Common on/off settings the palette flips, by their settings row.
const TOGGLES = [
  ["dictation_enabled", "enable-dictation"],
  ["dictation_live_preview", "live-preview"],
  ["auto_summary", "auto-summary"],
  ["meeting_live_chapters", "live-chapters"],
  ["show_floating_bar", "floating-bar"],
  ["hide_windows_from_screen_share", "hide-windows-from-screen-share"],
  ["privacy_mode", "privacy-mode"],
] as const satisfies ReadonlyArray<
  readonly [SettingKey, keyof typeof SETTINGS_INDEX]
>;

const fold = (value: string) =>
  value
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/**
 * The actions holding every word of `query` in their label or keywords, in
 * any case and with or without accents; those whose label holds the whole
 * query come first.
 */
export function filterActions<T extends { label: string; keywords: string }>(
  actions: T[],
  query: string,
) {
  const words = fold(query).split(/\s+/u).filter(Boolean);
  if (words.length === 0) return actions;
  const phrase = words.join(" ");
  return actions
    .flatMap((action) => {
      const label = fold(action.label);
      const haystack = `${label} ${fold(action.keywords)}`;
      if (!words.every((word) => haystack.includes(word))) return [];
      return [{ action, rank: label.includes(phrase) ? 0 : 1 }];
    })
    .sort((a, b) => a.rank - b.rank)
    .map(({ action }) => action);
}

function openSetting(id: SettingId, record = false) {
  const { tab, section } = settingPlace(id);
  openSettingsPage(tab, section);
  revealSetting(id, { record });
}

/** What the command palette can do now, apart from opening notes and pages. */
export function useCommandActions(): CommandAction[] {
  const { i18n, t } = useLingui();
  const navGroups = useSettingsNavGroups();
  const meeting = useListener((state) => state.live.status);
  const dictation = useDictationStatus((state) =>
    state.control ? (state.capturing ? "recording" : "ready") : "off",
  );
  const toggles = useConfigValues(TOGGLES.map(([key]) => key));
  const pageLabels = new Map(
    navGroups.flatMap((group) =>
      group.items.map((item) => [item.id, item.label] as const),
    ),
  );
  const translate = (message: MessageDescriptor) => i18n._(message);

  const actions: CommandAction[] = [];

  if (meeting !== "finalizing") {
    actions.push({
      id: "meeting",
      label: meeting === "active" ? t`Stop meeting` : t`Start meeting`,
      keywords: t`record recording listen call meeting`,
      icon: RadioButton,
      hint: null,
      run: () => {
        if (listenerStore.getState().live.status === "active") {
          listenerStore.getState().stop();
        } else {
          openNewNoteAndListen();
        }
      },
    });
  }

  actions.push(
    dictation === "off"
      ? {
          id: "dictation",
          label: t`Turn on dictation`,
          keywords: t`dictation voice typing enable`,
          icon: Microphone,
          hint: null,
          run: () => openSetting("enable-dictation"),
        }
      : {
          id: "dictation",
          label:
            dictation === "recording" ? t`Stop dictation` : t`Start dictation`,
          keywords: t`dictation voice typing speak`,
          icon: Microphone,
          hint: null,
          run: () => useDictationStatus.getState().control?.run("toggle"),
        },
    {
      id: "new-note",
      label: t`New note`,
      keywords: t`create note blank`,
      icon: Plus,
      hint: null,
      run: () => openNewNote(),
    },
    {
      id: "chat",
      label: t`Open chat`,
      keywords: t`chat ask assistant AI question`,
      icon: ChatCircle,
      hint: null,
      run: () => useTabs.getState().transitionChatMode({ type: "OPEN" }),
    },
    {
      id: "help",
      label: t`Ask how to use Librelog`,
      keywords: t`help how do I documentation support question`,
      icon: BookOpenText,
      hint: null,
      run: () => openHelpChat(),
    },
    {
      id: "diagnostics",
      label: t`Run diagnostics`,
      keywords: t`doctor check problem troubleshoot microphone model disk gpu`,
      icon: Stethoscope,
      hint: null,
      run: () => openSettingsPage("diagnostics"),
    },
  );

  for (const [key, id] of TOGGLES) {
    const entry = SETTINGS_INDEX[id];
    const page = pageLabels.get(entry.tab);
    if (page === undefined) continue;
    const title = translate(entry.title);
    const on = toggles[key] === true;
    actions.push({
      id: `toggle-${key}`,
      label: on ? t`Turn off: ${title}` : t`Turn on: ${title}`,
      keywords: `${translate(entry.keywords)} ${t`toggle setting`}`,
      icon: GearSix,
      hint: page,
      run: () => void setSettingValue(key, !on),
    });
  }

  for (const setting of shortcutSettings(translate, (tab) =>
    pageLabels.get(tab),
  )) {
    actions.push({
      id: `shortcut-${setting.id}`,
      label: t`Change shortcut: ${setting.title}`,
      keywords: `${setting.keywords} ${t`keyboard shortcut hotkey keys`}`,
      icon: Key,
      hint: setting.page,
      run: () => openSetting(setting.id, true),
    });
  }

  return actions;
}
