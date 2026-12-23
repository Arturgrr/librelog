import { useEffect, useRef } from "react";

import { cn } from "@anlg/utils";

import { SettingsApp } from "./general";
import { NotificationSettingsView } from "./general/notification";

import { LlmModelPicker } from "~/settings/ai/llm";
import { SttModelPicker } from "~/settings/ai/stt";
import { SettingsAnnotate } from "~/settings/annotate";
import { SettingsAppearance } from "~/settings/appearance";
import { SettingsAssistant } from "~/settings/assistant";
import { SettingsCapture } from "~/settings/capture";
import { SettingsIntegrations } from "~/settings/developers";
import { SettingsDiagnostics } from "~/settings/diagnostics";
import { SettingsDictation } from "~/settings/dictation";
import { SettingsDictionary } from "~/settings/dictionary";
import { SettingsHydrationBoundary } from "~/settings/hydration-boundary";
import { revealSetting, useSettingTarget } from "~/settings/links";
import { SettingsNotes } from "~/settings/notes";
import { SettingsOtherModels } from "~/settings/other-models";
import { SettingsPrivacy } from "~/settings/privacy";
import { StandardContentWrapper } from "~/shared/main";
import { SettingsShortcuts } from "~/shortcuts/page";
import {
  settingsPlace,
  type SettingsTab,
  type Tab,
} from "~/store/zustand/tabs";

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
  const { tab: activeTab, section } = settingsPlace(tab.state);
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
  }, [target, record, activeTab, section]);

  // Each page and part of a page opens at its top.
  useEffect(() => {
    scrollRef.current?.scrollTo({ top: 0 });
  }, [activeTab, section]);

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
          <SettingsPageContent tab={activeTab} />
        </div>
      </div>
    </div>
  );
}

function SettingsPageContent({ tab }: { tab: SettingsTab }) {
  switch (tab) {
    case "app":
      return <SettingsApp />;
    case "appearance":
      return <SettingsAppearance />;
    case "notifications":
      return <NotificationSettingsView />;
    case "shortcuts":
      return <SettingsShortcuts />;
    case "transcription":
      return <SttModelPicker variant="page" />;
    case "intelligence":
      return <LlmModelPicker variant="page" />;
    case "other-models":
      return <SettingsOtherModels />;
    case "notes":
      return <SettingsNotes />;
    case "dictation":
      return <SettingsDictation />;
    case "annotate":
      return <SettingsAnnotate />;
    case "capture":
      return <SettingsCapture />;
    case "assistant":
      return <SettingsAssistant />;
    case "dictionary":
      return <SettingsDictionary />;
    case "integrations":
      return <SettingsIntegrations />;
    case "privacy":
      return <SettingsPrivacy />;
    case "diagnostics":
      return <SettingsDiagnostics />;
  }
}
