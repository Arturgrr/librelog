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
  | SupportedWindowTabInput
  | { type: "automations" }
  | { type: "folders" }
  | { type: "tasks" }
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

export type SettingsTab =
  | "stats"
  | "insights"
  | "app"
  | "meetings"
  | "audio"
  | "appearance"
  | "notifications"
  | "developers"
  | "privacy"
  | "permissions"
  | "dictionary"
  | "dictation"
  | "dictation-history"
  | "annotate"
  | "capture"
  | "screen-memory"
  | "note-types"
  | "transcription"
  | "intelligence"
  | "assistant"
  | "release-notes"
  | "recovery"
  | "trash"
  | "diagnostics"
  | "todo"
  | "servers"
  | "cloud"
  | "spaces"
  | "links"
  | "agents"
  | "encryption"
  | "integrations";

const normalizeSettingsTab = (tab: string | null | undefined): SettingsTab => {
  switch (tab) {
    case "stats":
    case "insights":
    case "app":
    case "meetings":
    case "appearance":
    case "notifications":
    case "developers":
    case "privacy":
    case "permissions":
    case "dictionary":
    case "dictation":
    case "dictation-history":
    case "annotate":
    case "capture":
    case "screen-memory":
    case "note-types":
    case "transcription":
    case "intelligence":
    case "assistant":
    case "release-notes":
    case "recovery":
    case "trash":
    case "diagnostics":
    case "todo":
    case "servers":
    case "cloud":
    case "spaces":
    case "links":
    case "agents":
    case "encryption":
    case "integrations":
      return tab;
    case "audio":
      return "meetings";
    case "personalization":
      return "dictionary";
    default:
      return "app";
  }
};

type SettingsState = {
  tab: SettingsTab | null;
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
      return { ...base, type: "tasks" };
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
      return {
        ...base,
        type: "settings",
        state: {
          tab: normalizeSettingsTab(subtab),
        },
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
      return `tasks`;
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
