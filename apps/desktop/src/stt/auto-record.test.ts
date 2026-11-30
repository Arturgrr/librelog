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

  test("walks Accessibility only when a browser could hold a call you chose", () => {
    expect(needsMeetingInspection([chrome], ["googleMeet"])).toBe(true);
    expect(needsMeetingInspection([chrome], ["facetime"])).toBe(false);
    expect(needsMeetingInspection([zoom], ["googleMeet"])).toBe(false);
  });
});
