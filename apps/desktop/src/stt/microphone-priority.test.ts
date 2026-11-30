import { describe, expect, test } from "vitest";

import {
  microphoneAfterDeviceChange,
  pickMicrophone,
} from "./microphone-priority";

const order = ["AirPods", "USB Mic", "MacBook Pro Microphone"];

describe("microphone priority", () => {
  test("records from the first connected microphone in the order, or the chosen one", () => {
    expect(
      pickMicrophone(order, ["MacBook Pro Microphone", "USB Mic"], ""),
    ).toBe("USB Mic");
    expect(pickMicrophone(order, ["Webcam"], "Webcam")).toBe("Webcam");
    expect(pickMicrophone([], ["USB Mic"], "")).toBe("");
  });

  test("a recording moves on only when its microphone disappears, never back mid-recording", () => {
    const all = ["AirPods", "USB Mic", "MacBook Pro Microphone"];
    expect(microphoneAfterDeviceChange("USB Mic", order, all, "")).toBeNull();
    expect(
      microphoneAfterDeviceChange(
        "AirPods",
        order,
        ["USB Mic", "MacBook Pro Microphone"],
        "",
      ),
    ).toBe("USB Mic");
    expect(microphoneAfterDeviceChange("USB Mic", order, ["Webcam"], "")).toBe(
      "",
    );
  });
});
