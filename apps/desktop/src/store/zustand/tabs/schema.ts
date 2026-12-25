import type {
  ChangelogState,
  ContactsState,
  EditorView,
  SessionsState as WindowsSessionsState,
  TabInput as WindowsTabInput,
  TemplatesState,
} from "@anlg/plugin-windows";

export type { EditorView };

export type SessionsState = WindowsSessionsState;

type WindowsSupportedWindowTabInput = Exclude<
  WindowsTabInput,
  { type: "extension" } | { type: "extensions" } | { type: "folders" }
>;

export type SupportedWindowTabInput = WindowsSupportedWindowTabInput;

export type TabInput =
  | Exclude<SupportedWindowTabInput, { type: "settings" }>
  | {
      type: "settings";
      state?: { tab: string | null; section?: string | null } | null;
    }
  | { type: "automations" }
  | { type: "folders" }
  | { type: "tasks" }
  | { type: "notes" }
  | { type: "tag"; id: string }
  | { type: "dictations" }
  | { type: "captures" }
  | { type: "screen_memory" }
  | { type: "insights" }
  | { type: "trash" }
  | { type: "coding_agent" };

export const isTabInputSupported = (
  tab: WindowsTabInput,
): tab is SupportedWindowTabInput => {
  return (
    tab.type !== "extension" &&
    tab.type !== "extensions" &&
    tab.type !== "folders"
  );
};

const SETTINGS_TABS = [
  "app",
  "appearance",
  "notifications",
  "shortcuts",
  "transcription",
  "intelligence",
  "other-models",
  "notes",
  "dictation",
  "annotate",
  "capture",
  "assistant",
  "dictionary",
  "integrations",
  "labs",
  "privacy",
  "diagnostics",
] as const;
export type SettingsTab = (typeof SETTINGS_TABS)[number];

export type SettingsPlace = { tab: SettingsTab; section?: string | null };

/** Where the settings that had a page of their own live now. */
const MOVED_SETTINGS_TABS: Record<string, SettingsPlace> = {
  meetings: { tab: "notes" },
  audio: { tab: "notes", section: "recording" },
  personalization: { tab: "dictionary" },
  developers: { tab: "integrations" },
  permissions: { tab: "privacy", section: "permissions" },
  "dictation-history": { tab: "dictation", section: "history" },
  "screen-memory": { tab: "capture", section: "memory" },
  recovery: { tab: "diagnostics", section: "recovery" },
};

export function settingsPlace(
  state: { tab?: string | null; section?: string | null } | null | undefined,
): {
  tab: SettingsTab;
  section: string | null;
} {
  const tab = state?.tab;
  const place = (SETTINGS_TABS as readonly unknown[]).includes(tab)
    ? { tab: tab as SettingsTab, section: state?.section }
    : ((tab ? MOVED_SETTINGS_TABS[tab] : undefined) ?? { tab: "app" as const });
  return { tab: place.tab, section: place.section ?? null };
}

type SettingsState = {
  tab: SettingsTab | null;
  /** The part of the page shown; its first one when null. */
  section?: string | null;
};

type DailySummaryState = {
  activeTab: "timeline" | "raw" | null;
};

type BaseTab = {
  active: boolean;
  slotId: string;
  pinned: boolean;
  returnToSlotId?: string;
  returnToTabId?: string;
};

export type Tab =
  | (BaseTab & {
      type: "sessions";
      id: string;
      state: SessionsState;
    })
  | (BaseTab & {
      type: "contacts";
      state: ContactsState;
    })
  | (BaseTab & {
      type: "templates";
      state: TemplatesState;
    })
  | (BaseTab & { type: "automations" })
  | (BaseTab & { type: "folders" })
  | (BaseTab & { type: "tasks" })
  | (BaseTab & { type: "notes" })
  | (BaseTab & { type: "tag"; id: string })
  | (BaseTab & { type: "dictations" })
  | (BaseTab & { type: "captures" })
  | (BaseTab & { type: "screen_memory" })
  | (BaseTab & { type: "insights" })
  | (BaseTab & { type: "trash" })
  | (BaseTab & { type: "coding_agent" })
  | (BaseTab & {
      type: "humans";
      id: string;
    })
  | (BaseTab & { type: "organizations"; id: string })
  | (BaseTab & { type: "empty" })
  | (BaseTab & {
      type: "changelog";
      state: ChangelogState;
    })
  | (BaseTab & { type: "settings"; state: SettingsState })
  | (BaseTab & { type: "onboarding" })
  | (BaseTab & { type: "edit"; requestId: string })
  | (BaseTab & {
      type: "daily_summary";
      id: string;
      state: DailySummaryState;
    });

export const getDefaultState = (tab: TabInput): Tab => {
  const base = { active: false, slotId: "", pinned: false };

  switch (tab.type) {
    case "sessions":
      return {
        ...base,
        type: "sessions",
        id: tab.id,
        state: tab.state ?? {
          view: null,
          autoStart: null,
        },
      };
    case "contacts":
      return {
        ...base,
        type: "contacts",
        state: tab.state ?? {
          selected: null,
        },
      };
    case "templates":
      return {
        ...base,
        type: "templates",
        state: tab.state ?? {
          showHomepage: false,
          selectedMineId: null,
        },
      };
    case "automations":
      return { ...base, type: "automations" };
    case "folders":
      return { ...base, type: "folders" };
    case "tasks":
    case "notes":
    case "dictations":
    case "captures":
    case "screen_memory":
    case "insights":
    case "trash":
      return { ...base, type: tab.type };
    case "tag":
      return { ...base, type: "tag", id: tab.id };
    case "coding_agent":
      return { ...base, type: "coding_agent" };
    case "humans":
      return { ...base, type: "humans", id: tab.id };
    case "organizations":
      return { ...base, type: "organizations", id: tab.id };
    case "empty":
      return { ...base, type: "empty" };
    case "changelog":
      return {
        ...base,
        type: "changelog",
        state: tab.state,
      };
    case "settings": {
      const subtab = tab.state?.tab as string | null | undefined;
      if (subtab === "automations") {
        return { ...base, type: "automations" };
      }
      if (subtab === "folders") {
        return { ...base, type: "folders" };
      }
      if (subtab === "note-types") {
        return { ...base, type: "templates", state: {} } as Tab;
      }
      if (subtab === "trash" || subtab === "insights") {
        return { ...base, type: subtab };
      }
      return {
        ...base,
        type: "settings",
        state: settingsPlace(tab.state),
      };
    }
    case "onboarding":
      return { ...base, type: "onboarding" };
    case "edit":
      return { ...base, type: "edit", requestId: tab.requestId };
    default:
      const _exhaustive: never = tab;
      return _exhaustive;
  }
};

export const uniqueIdfromTab = (tab: Tab): string => {
  switch (tab.type) {
    case "sessions":
      return `sessions-${tab.id}`;
    case "humans":
      return `humans-${tab.id}`;
    case "organizations":
      return `organizations-${tab.id}`;
    case "contacts":
      return `contacts`;
    case "templates":
      return `templates`;
    case "automations":
      return `automations`;
    case "folders":
      return `folders`;
    case "tasks":
    case "notes":
    case "dictations":
    case "captures":
    case "screen_memory":
    case "insights":
    case "trash":
      return tab.type;
    case "tag":
      return `tag-${tab.id}`;
    case "coding_agent":
      return `coding_agent`;
    case "empty":
      return `empty-${tab.slotId}`;
    case "changelog":
      return "changelog";
    case "settings":
      return `settings`;
    case "onboarding":
      return `onboarding`;
    case "edit":
      return `edit-${tab.requestId}`;
    case "daily_summary":
      return `daily_summary-${tab.id}`;
  }
};

export const isSameTab = (a: Tab, b: Tab) => {
  return uniqueIdfromTab(a) === uniqueIdfromTab(b);
};
