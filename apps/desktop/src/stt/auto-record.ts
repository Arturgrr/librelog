import type {
  MeetingAccessibilityInspection,
  MeetingPlatform,
} from "@anlg/plugin-detect";

import { inspectionShowsActiveMeeting } from "./meeting-accessibility";
import {
  BROWSER_AUTO_STOP_APP_IDS,
  getNotificationAppName,
  type MicApp,
} from "./meeting-apps";

export const AUTO_RECORD_APPS = [
  { key: "zoom", name: "Zoom" },
  { key: "googleMeet", name: "Google Meet" },
  { key: "microsoftTeams", name: "Microsoft Teams" },
  { key: "slack", name: "Slack" },
  { key: "webex", name: "Webex" },
  { key: "discord", name: "Discord" },
  { key: "facetime", name: "FaceTime" },
] as const;

export type AutoRecordAppKey = (typeof AUTO_RECORD_APPS)[number]["key"];

const WEB_PLATFORM_KEYS: Partial<Record<MeetingPlatform, AutoRecordAppKey>> = {
  zoom: "zoom",
  googleMeet: "googleMeet",
  microsoftTeams: "microsoftTeams",
  slack: "slack",
  webex: "webex",
  discord: "discord",
};

const WEB_KEYS = new Set<string>(Object.values(WEB_PLATFORM_KEYS));

// Accessibility is walked only when a browser could hold a call you chose.
export function needsMeetingInspection(apps: MicApp[], selected: string[]) {
  return (
    selected.some((key) => WEB_KEYS.has(key)) &&
    apps.some((app) => BROWSER_AUTO_STOP_APP_IDS.has(app.id))
  );
}

// A desktop meeting app on the microphone is in a call. A browser on the
// microphone counts only when Accessibility finds that call in one of its
// windows, so a voice memo or a dictation site never starts a recording.
export function getAutoRecordApps({
  selected,
  apps,
  inspections,
}: {
  selected: string[];
  apps: MicApp[];
  inspections: MeetingAccessibilityInspection[];
}): { app: MicApp; name: string }[] {
  const chosen = new Set(selected);

  return apps.flatMap((app) => {
    if (BROWSER_AUTO_STOP_APP_IDS.has(app.id)) {
      const inspection = inspections.find(
        (inspection) =>
          inspection.app.id === app.id &&
          inspectionShowsActiveMeeting(inspection) &&
          chosen.has(WEB_PLATFORM_KEYS[inspection.platform] ?? ""),
      );
      const key = inspection && WEB_PLATFORM_KEYS[inspection.platform];
      const entry = AUTO_RECORD_APPS.find((entry) => entry.key === key);
      return entry ? [{ app, name: entry.name }] : [];
    }

    const name = getNotificationAppName(app);
    const entry = AUTO_RECORD_APPS.find((entry) => entry.name === name);
    return entry && chosen.has(entry.key) ? [{ app, name: entry.name }] : [];
  });
}
