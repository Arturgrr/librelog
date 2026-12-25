import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  enabled: true,
  meetingStop: null as null | (() => void),
  settingsChange: null as
    | null
    | ((event: { payload: Record<string, unknown> }) => void),
  settings: {
    current: {
      floating_bar_opacity: 0.78,
      live_caption_opacity: 0.3,
      live_caption_width: 440,
      live_caption_line_count: 1,
      live_caption_position: "topCenter",
      live_caption_minimized: true,
    },
  },
  floatingBarShow: vi.fn(async () => ({ status: "ok", data: null })),
  floatingBarHide: vi.fn(async () => ({ status: "ok", data: null })),
  floatingBarUpdate: vi.fn(async () => ({ status: "ok", data: null })),
  liveCaptionShow: vi.fn(async () => ({ status: "ok", data: null })),
  liveCaptionHide: vi.fn(async () => ({ status: "ok", data: null })),
  liveCaptionUpdate: vi.fn(async () => ({ status: "ok", data: null })),
  windowShow: vi.fn(async () => ({ status: "ok", data: null })),
  listen: vi.fn(async () => vi.fn()),
  setSettingValue: vi.fn(async () => undefined),
  setSettingValues: vi.fn(),
  subscribeMeetingFloatData: vi.fn(async () => vi.fn(async () => undefined)),
  listenerState: {
    live: {
      status: "active",
      sessionId: "session-1",
      amplitude: { mic: 0, speaker: 0 },
      captureHealth: { mic: null, speaker: null, unavailable: false },
      degraded: null,
      lastError: null,
      liveTranscriptionActive: true,
      paused: false,
      muted: false,
      mutedBy: { you: false, callApp: false },
    },
    liveSegments: [],
    liveCaptionText: "we should ship this",
    stop: vi.fn(),
  },
  subscribeListener: vi.fn(() => vi.fn()),
  mainWindowFocused: false,
  focusAnswer: null as null | Promise<boolean>,
  focusChanged: null as null | ((event: { payload: boolean }) => void),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isFocused: async () => mocks.focusAnswer ?? mocks.mainWindowFocused,
    onFocusChanged: async (callback: (event: { payload: boolean }) => void) => {
      mocks.focusChanged = callback;
      return vi.fn();
    },
  }),
}));

vi.mock("@tauri-apps/plugin-os", () => ({
  platform: () => "macos",
}));

vi.mock("@anlg/plugin-windows", () => ({
  commands: {
    floatingBarShow: mocks.floatingBarShow,
    floatingBarHide: mocks.floatingBarHide,
    floatingBarUpdate: mocks.floatingBarUpdate,
    liveCaptionShow: mocks.liveCaptionShow,
    liveCaptionHide: mocks.liveCaptionHide,
    liveCaptionUpdate: mocks.liveCaptionUpdate,
    windowShow: mocks.windowShow,
  },
  events: {
    floatingBarOpenMain: { listen: mocks.listen },
    floatingBarSetPaused: { listen: mocks.listen },
    floatingBarSetMicMuted: { listen: mocks.listen },
    floatingBarPeek: { listen: mocks.listen },
    floatingBarSettingsChange: {
      listen: vi.fn(async (callback) => {
        mocks.settingsChange = callback;
        return vi.fn();
      }),
    },
    floatingBarStop: {
      listen: vi.fn(async (callback) => {
        mocks.meetingStop = callback;
        return vi.fn();
      }),
    },
  },
}));

vi.mock("./hooks", () => ({
  createMeetingFloatLabelContext: vi.fn(() => undefined),
  createMeetingFloatRenderRequest: vi.fn(() => null),
  loadMeetingFloatData: vi.fn(async () => ({ sessions: {}, humanNames: {} })),
  subscribeMeetingFloatData: mocks.subscribeMeetingFloatData,
}));

vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: vi.fn(async () => ({
    values: mocks.settings.current,
    hasValues: new Set(Object.keys(mocks.settings.current)),
  })),
  setSettingValue: mocks.setSettingValue,
  useSetSettingValues: () => mocks.setSettingValues,
  useStoredSettingValue: () => ({ value: undefined, hasValue: false }),
}));

vi.mock("~/shared/config", () => ({
  useConfigValue: () => mocks.enabled,
  useConfigValues: () => mocks.settings.current,
}));

vi.mock("~/store/zustand/listener/instance", () => ({
  listenerStore: {
    getState: () => mocks.listenerState,
    subscribe: mocks.subscribeListener,
  },
}));

import { FloatingMeetingWindowHost } from "./host";

describe("FloatingMeetingWindowHost", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.meetingStop = null;
    mocks.settingsChange = null;
    mocks.enabled = true;
    mocks.mainWindowFocused = false;
    mocks.focusAnswer = null;
    mocks.focusChanged = null;
    mocks.listenerState.live.status = "active";
    mocks.settings.current = {
      floating_bar_opacity: 0.78,
      live_caption_opacity: 0.3,
      live_caption_width: 440,
      live_caption_line_count: 1,
      live_caption_position: "topCenter",
      live_caption_minimized: true,
    };
  });

  afterEach(() => {
    cleanup();
  });

  it("updates overlay settings without hiding the active floating panel", async () => {
    const view = render(<FloatingMeetingWindowHost />);

    await waitFor(() => {
      expect(mocks.floatingBarShow).toHaveBeenCalledOnce();
      expect(mocks.floatingBarUpdate).toHaveBeenLastCalledWith(
        expect.objectContaining({ liveCaptionMinimized: true }),
      );
    });

    mocks.settings.current = {
      ...mocks.settings.current,
      live_caption_minimized: false,
    };
    view.rerender(<FloatingMeetingWindowHost />);

    await waitFor(() => {
      expect(mocks.floatingBarUpdate).toHaveBeenLastCalledWith(
        expect.objectContaining({
          liveCaptionMinimized: false,
          transcriptBubbles: null,
        }),
      );
    });
    expect(mocks.liveCaptionShow).not.toHaveBeenCalled();
    expect(mocks.liveCaptionHide).toHaveBeenCalled();
    expect(mocks.floatingBarShow).toHaveBeenCalledOnce();
    expect(mocks.floatingBarHide).not.toHaveBeenCalled();
  });

  it("turns the floating bar off from the bar and back on during a meeting", async () => {
    const view = render(<FloatingMeetingWindowHost />);
    await waitFor(() => {
      expect(mocks.floatingBarShow).toHaveBeenCalledOnce();
      expect(mocks.settingsChange).not.toBeNull();
    });

    mocks.settingsChange?.({
      payload: {
        floatingBarOpacity: null,
        liveCaptionOpacity: null,
        liveCaptionWidth: null,
        liveCaptionLineCount: null,
        liveCaptionPosition: null,
        liveCaptionMinimized: null,
        showFloatingBar: false,
      },
    });
    expect(mocks.setSettingValues).toHaveBeenCalledWith({
      show_floating_bar: false,
    });

    mocks.enabled = false;
    view.rerender(<FloatingMeetingWindowHost />);
    await waitFor(() => {
      expect(mocks.floatingBarHide).toHaveBeenCalled();
    });

    mocks.enabled = true;
    view.rerender(<FloatingMeetingWindowHost />);
    await waitFor(() => {
      expect(mocks.floatingBarShow).toHaveBeenCalledTimes(2);
    });
  });

  it("hides the floating bar while the main window is in front and shows it again after", async () => {
    mocks.mainWindowFocused = true;
    render(<FloatingMeetingWindowHost />);
    await waitFor(() => {
      expect(mocks.floatingBarHide).toHaveBeenCalled();
      expect(mocks.focusChanged).not.toBeNull();
    });
    expect(mocks.floatingBarShow).not.toHaveBeenCalled();

    mocks.focusChanged?.({ payload: false });
    await waitFor(() => {
      expect(mocks.floatingBarShow).toHaveBeenCalledOnce();
    });

    mocks.floatingBarHide.mockClear();
    mocks.focusChanged?.({ payload: true });
    await waitFor(() => {
      expect(mocks.floatingBarHide).toHaveBeenCalled();
    });
  });

  it("keeps a focus change that arrives before the first focus answer", async () => {
    let answer!: (focused: boolean) => void;
    mocks.focusAnswer = new Promise((resolve) => {
      answer = resolve;
    });
    render(<FloatingMeetingWindowHost />);
    await waitFor(() => {
      expect(mocks.focusChanged).not.toBeNull();
      expect(mocks.floatingBarShow).toHaveBeenCalledOnce();
    });

    mocks.focusChanged?.({ payload: false });
    answer(true);
    await mocks.focusAnswer;
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(mocks.floatingBarHide).not.toHaveBeenCalled();
  });
});
