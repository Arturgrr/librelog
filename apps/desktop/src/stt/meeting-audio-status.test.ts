import { expect, test } from "vitest";

import { resolveMeetingAudioSource } from "./meeting-audio-status";

test("a source picked for one meeting never leaks into another recording", () => {
  const choice = { sessionId: "a", source: "app:Zoom" };
  expect(resolveMeetingAudioSource("device:usb", null, "a")).toBe("device:usb");
  expect(resolveMeetingAudioSource("device:usb", choice, null)).toBe(
    "app:Zoom",
  );
  expect(resolveMeetingAudioSource("device:usb", choice, "a")).toBe("app:Zoom");
  expect(resolveMeetingAudioSource("device:usb", choice, "b")).toBe(
    "device:usb",
  );
});
