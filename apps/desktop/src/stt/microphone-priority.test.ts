import { act, renderHook } from "@testing-library/react";
import { describe, expect, test, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  retryAudioCapture: vi.fn(),
}));
vi.mock("@anlg/plugin-transcription", () => ({
  commands: {
    listMicrophoneDevices: async () => ({ status: "ok", data: ["Headset"] }),
    retryAudioCapture: mocks.retryAudioCapture,
  },
}));
vi.mock("@anlg/ui/components/ui/toast", () => ({ toast: { info: vi.fn() } }));
vi.mock("./window-control", () => ({ isMainWebviewWindow: () => true }));
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) =>
    key === "microphone_priority" ? ["Headset"] : "",
}));

import {
  microphoneAfterDeviceChange,
  pickMicrophone,
  useMicrophoneFailover,
} from "./microphone-priority";

import type { ListenerStore } from "~/store/zustand/listener";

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

  test("tries a failed switch to the next microphone again on the next check", async () => {
    vi.useFakeTimers();
    try {
      mocks.retryAudioCapture
        .mockResolvedValueOnce({ status: "error", error: "busy" })
        .mockResolvedValue({ status: "ok", data: null });
      const store = {
        getState: () => ({
          live: { status: "active", sessionId: "meeting", device: "USB Mic" },
        }),
      } as unknown as ListenerStore;
      renderHook(() => useMicrophoneFailover(store));
      await act(() => vi.advanceTimersByTimeAsync(3_000));
      await act(() => vi.advanceTimersByTimeAsync(3_000));
      expect(mocks.retryAudioCapture.mock.calls).toEqual([
        ["meeting", "Headset"],
        ["meeting", "Headset"],
      ]);
    } finally {
      vi.useRealTimers();
    }
  });
});
