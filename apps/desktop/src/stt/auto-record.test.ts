import { describe, expect, test } from "vitest";

import type { MeetingAccessibilityInspection } from "@anlg/plugin-detect";

import { getAutoRecordApps, needsMeetingInspection } from "./auto-record";

const zoom = { id: "us.zoom.xos", name: "zoom.us" };
const chrome = { id: "com.google.Chrome", name: "Google Chrome" };

function meetInspection(
  overrides: Partial<MeetingAccessibilityInspection> = {},
): MeetingAccessibilityInspection {
  return {
    activeCall: true,
    app: chrome,
    pid: 1,
    platform: "googleMeet",
    surface: "web",
    accessibilityTrusted: true,
    windowTitle: "Meet - Standup",
    remoteScreenShare: false,
    warnings: [],
    ...overrides,
  };
}

describe("getAutoRecordApps", () => {
  test("records only calls in the apps you chose", () => {
    expect(
      getAutoRecordApps({ selected: ["zoom"], apps: [zoom], inspections: [] }),
    ).toEqual([{ app: zoom, name: "Zoom" }]);
    expect(
      getAutoRecordApps({ selected: ["slack"], apps: [zoom], inspections: [] }),
    ).toEqual([]);
  });

  test("records a browser only when Accessibility finds the chosen call in it", () => {
    expect(
      getAutoRecordApps({
        selected: ["googleMeet"],
        apps: [chrome],
        inspections: [meetInspection()],
      }),
    ).toEqual([{ app: chrome, name: "Google Meet" }]);
    expect(
      getAutoRecordApps({
        selected: ["googleMeet"],
        apps: [chrome],
        inspections: [],
      }),
    ).toEqual([]);
    expect(
      getAutoRecordApps({
        selected: ["googleMeet"],
        apps: [chrome],
        inspections: [meetInspection({ activeCall: false })],
      }),
    ).toEqual([]);
  });

  // Windows names apps on the microphone after their executables, and the
  // Accessibility walk names them the same way.
  test("records Windows call apps named by their executables", () => {
    const teams = { id: "ms-teams", name: "ms-teams" };
    const webex = { id: "ciscocollabhost", name: "CiscoCollabHost" };
    expect(
      getAutoRecordApps({
        selected: ["microsoftTeams", "webex"],
        apps: [teams, webex],
        inspections: [],
      }),
    ).toEqual([
      { app: teams, name: "Microsoft Teams" },
      { app: webex, name: "Webex" },
    ]);

    const edge = { id: "msedge", name: "msedge" };
    const brave = { id: "brave", name: "brave" };
    expect(needsMeetingInspection([brave], ["googleMeet"])).toBe(true);
    expect(
      getAutoRecordApps({
        selected: ["googleMeet"],
        apps: [edge],
        inspections: [meetInspection({ app: edge })],
      }),
    ).toEqual([{ app: edge, name: "Google Meet" }]);
  });

  test("walks Accessibility only when a browser could hold a call you chose", () => {
    expect(needsMeetingInspection([chrome], ["googleMeet"])).toBe(true);
    expect(needsMeetingInspection([chrome], ["facetime"])).toBe(false);
    expect(needsMeetingInspection([zoom], ["googleMeet"])).toBe(false);
  });
});
