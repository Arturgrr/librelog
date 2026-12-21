import { describe, expect, it } from "vitest";

import { getMeetingPlatformNameForMicApp } from "./meeting-apps";

describe("meeting app platform names", () => {
  it("only promotes explicitly classified meeting apps", () => {
    expect(getMeetingPlatformNameForMicApp({ id: "zoom", name: "Zoom" })).toBe(
      "Zoom",
    );
    expect(
      getMeetingPlatformNameForMicApp({
        id: "com.apple.FaceTime",
        name: "FaceTime",
      }),
    ).toBeNull();
  });

  it("recognizes Windows call apps by their executables", () => {
    for (const [app, platform] of [
      [{ id: "ms-teams", name: "ms-teams" }, "Microsoft Teams"],
      [{ id: "ciscocollabhost", name: "CiscoCollabHost" }, "Webex"],
      [{ id: "atmgr", name: "atmgr" }, "Webex"],
      [{ id: "whatsapp.root", name: "WhatsApp.Root" }, "WhatsApp"],
      [{ id: "discord", name: "Discord" }, "Discord"],
    ] as const) {
      expect(getMeetingPlatformNameForMicApp(app)).toBe(platform);
    }
  });
});
