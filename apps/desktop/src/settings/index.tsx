import { useEffect, useRef } from "react";

import { cn } from "@anlg/utils";

import {
  SettingsApp,
  SettingsMeetings,
  SettingsNotifications,
  SettingsPermissions,
} from "./general";
import { SettingsTodo } from "./todo";

import { SettingsDictationHistory } from "~/dictation/history/page";
import { LlmModelPicker } from "~/settings/ai/llm";
import { SttModelPicker } from "~/settings/ai/stt";
import { SettingsAnnotate } from "~/settings/annotate";
import { SettingsAppearance } from "~/settings/appearance";
import { SettingsAssistant } from "~/settings/assistant";
import { SettingsCapture } from "~/settings/capture";
import { SettingsDevelopers } from "~/settings/developers";
import { SettingsDiagnostics } from "~/settings/diagnostics";
import { SettingsDictation } from "~/settings/dictation";
import { SettingsDictionary } from "~/settings/dictionary";
import { SettingsHydrationBoundary } from "~/settings/hydration-boundary";
import { revealSetting, useSettingTarget } from "~/settings/links";
import { SettingsNoteTypes } from "~/settings/note-types";
import { SettingsPrivacy } from "~/settings/privacy";
import { SettingsRecovery } from "~/settings/recovery";
import { SettingsReleaseNotes } from "~/settings/release-notes";
import { SettingsScreenMemory } from "~/settings/screen-memory";
import {
  SettingsAgents,
  SettingsCloud,
  SettingsEncryption,
  SettingsIntegrations,
  SettingsLinks,
  SettingsServers,
  SettingsSpaces,
} from "~/settings/servers/pages";
import { SettingsInsights } from "~/settings/stats";
import { SettingsTrash } from "~/settings/trash";
import { StandardContentWrapper } from "~/shared/main";
import { type Tab } from "~/store/zustand/tabs";

export function TabContentSettings({
  tab,
}: {
  tab: Extract<Tab, { type: "settings" }>;
}) {
  return (
    <StandardContentWrapper>
      <SettingsHydrationBoundary>
        <SettingsView tab={tab} />
      </SettingsHydrationBoundary>
    </StandardContentWrapper>
  );
}

function SettingsView({ tab }: { tab: Extract<Tab, { type: "settings" }> }) {
  const requestedTab = tab.state.tab as string | undefined;
  const activeTab =
    requestedTab === "personalization"
      ? "dictionary"
      : requestedTab === "audio"
        ? "meetings"
        : (tab.state.tab ?? "app");
  const scrollRef = useRef<HTMLDivElement>(null);
  const target = useSettingTarget((state) => state.target);
  const record = useSettingTarget((state) => state.record);

  useEffect(() => {
    const container = scrollRef.current;
    if (!target || !container) return;
    let highlighted: Element | null = null;
    let clearHighlight: ReturnType<typeof setTimeout> | undefined;
    // A page's rows can appear after its settings load, so look for a while.
    const started = Date.now();
    const find = setInterval(() => {
      const row = container.querySelector(
        `[data-setting-id="${CSS.escape(target)}"]`,
      );
      if (!row && Date.now() - started < 3_000) return;
      clearInterval(find);
      revealSetting(null);
      if (!row) return;
      row.scrollIntoView({ block: "center", behavior: "smooth" });
      row.setAttribute("data-setting-highlighted", "");
      highlighted = row;
      // A shortcut row marks its recorder's button; any other row offers its
      // first control.
      if (record)
        (
          row.querySelector<HTMLElement>("[data-shortcut-record]") ??
          row.querySelector<HTMLElement>("button:not(:disabled)")
        )?.click();
      clearHighlight = setTimeout(
        () => row.removeAttribute("data-setting-highlighted"),
        2_000,
      );
    }, 100);
    return () => {
      clearInterval(find);
      clearTimeout(clearHighlight);
      highlighted?.removeAttribute("data-setting-highlighted");
    };
  }, [target, record, activeTab]);

  const renderContent = () => {
    switch (activeTab) {
      case "stats":
      case "insights":
        return <SettingsInsights />;
      case "app":
        return <SettingsApp />;
      case "meetings":
        return <SettingsMeetings />;
      case "appearance":
        return <SettingsAppearance />;
      case "notifications":
        return <SettingsNotifications />;
      case "permissions":
        return <SettingsPermissions />;
      case "privacy":
        return <SettingsPrivacy />;
      case "developers":
        return <SettingsDevelopers />;
      case "dictionary":
        return <SettingsDictionary />;
      case "dictation":
        return <SettingsDictation />;
      case "dictation-history":
        return <SettingsDictationHistory />;
      case "annotate":
        return <SettingsAnnotate />;
      case "capture":
        return <SettingsCapture />;
      case "screen-memory":
        return <SettingsScreenMemory />;
      case "note-types":
        return <SettingsNoteTypes />;
      case "transcription":
        return <SttModelPicker variant="page" />;
      case "intelligence":
        return <LlmModelPicker variant="page" />;
      case "assistant":
        return <SettingsAssistant />;
      case "release-notes":
        return <SettingsReleaseNotes />;
      case "recovery":
        return <SettingsRecovery />;
      case "trash":
        return <SettingsTrash />;
      case "diagnostics":
        return <SettingsDiagnostics />;
      case "todo":
        return <SettingsTodo />;
      case "servers":
        return <SettingsServers />;
      case "cloud":
        return <SettingsCloud />;
      case "spaces":
        return <SettingsSpaces />;
      case "links":
        return <SettingsLinks />;
      case "agents":
        return <SettingsAgents />;
      case "encryption":
        return <SettingsEncryption />;
      case "integrations":
        return <SettingsIntegrations />;
      default:
        return <SettingsApp />;
    }
  };

  return (
    <div
      data-settings-content
      className="bg-card dark:bg-accent flex h-full min-h-0 w-full min-w-0 flex-1 flex-col overflow-hidden"
    >
      <div className="relative min-h-0 w-full min-w-0 flex-1 overflow-hidden">
        <div
          ref={scrollRef}
          className={cn([
            "scroll-fade-y scrollbar-hide h-full min-h-0 w-full min-w-0 overflow-x-hidden overflow-y-auto px-6 pt-6 pb-10",
          ])}
        >
          {renderContent()}
        </div>
      </div>
    </div>
  );
}
