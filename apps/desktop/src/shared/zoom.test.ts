import { cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  emit: vi.fn((_event: string, _payload: unknown) => Promise.resolve()),
  listeners: [] as Array<
    (event: {
      payload: {
        factor: number;
        sequence: number;
        source: string;
        timestamp: number;
      };
    }) => void
  >,
  label: "main",
  commandListeners: [] as Array<(event: { payload: string }) => void>,
  setSettingValue: vi.fn((_key: string, _value: number) => Promise.resolve()),
  stored: {
    values: {} as Record<string, unknown>,
    hasValues: new Set<string>(),
  },
  setZoom: vi.fn(() => Promise.resolve()),
  setMinSize: vi.fn(() => Promise.resolve()),
  setSize: vi.fn(() => Promise.resolve()),
}));

vi.mock("@tauri-apps/api/window", () => ({
  LogicalSize: class {
    constructor(
      public width: number,
      public height: number,
    ) {}
  },
  currentMonitor: () => Promise.resolve(null),
  getCurrentWindow: () => ({
    label: "main",
    scaleFactor: () => Promise.resolve(1),
    innerSize: () =>
      Promise.resolve({
        toLogical: () => ({ width: 800, height: 600 }),
      }),
    setMinSize: mocks.setMinSize,
    setSize: mocks.setSize,
  }),
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: mocks.emit,
  listen: (
    _event: string,
    handler: (event: {
      payload: {
        factor: number;
        sequence: number;
        source: string;
        timestamp: number;
      };
    }) => void,
  ) => {
    mocks.listeners.push(handler);
    return Promise.resolve(() => {});
  },
}));

vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ label: mocks.label, setZoom: mocks.setZoom }),
}));

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({
    listen: (_event: string, handler: (event: { payload: string }) => void) => {
      mocks.commandListeners.push(handler);
      return Promise.resolve(() => {});
    },
  }),
}));

vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: () => Promise.resolve(mocks.stored),
  setSettingValue: mocks.setSettingValue,
}));

import {
  DEFAULT_ZOOM_FACTOR,
  readZoomFactor,
  scaleWindowMinSize,
  stepZoomFactor,
  useZoomShortcuts,
  ZOOM_CSS_VARIABLE,
  ZOOM_CHANGED_EVENT,
  ZOOM_STORAGE_KEY,
  ZOOM_STEPS,
} from "./zoom";

describe("scaleWindowMinSize", () => {
  it("scales the base minimum size by the zoom factor", () => {
    expect(scaleWindowMinSize({ width: 500, height: 500 }, 1.5, null)).toEqual({
      width: 750,
      height: 750,
    });
  });

  it("never exceeds the monitor work area", () => {
    expect(
      scaleWindowMinSize({ width: 500, height: 500 }, 3, {
        width: 1440,
        height: 900,
      }),
    ).toEqual({ width: 1440, height: 900 });
  });
});

describe("stepZoomFactor", () => {
  it.each([
    [1, "in", 1.1],
    [1, "out", 0.9],
    [
      ZOOM_STEPS[ZOOM_STEPS.length - 1],
      "in",
      ZOOM_STEPS[ZOOM_STEPS.length - 1],
    ],
    [ZOOM_STEPS[0], "out", ZOOM_STEPS[0]],
    [2, "reset", DEFAULT_ZOOM_FACTOR],
    [1.05, "in", 1.1],
    [1.05, "out", 1],
  ] as const)("steps from %s %s to %s", (from, direction, expected) => {
    expect(stepZoomFactor(from, direction)).toBe(expected);
  });
});

describe("readZoomFactor", () => {
  const storage = (value: string | null) => ({ getItem: vi.fn(() => value) });

  it.each([
    [null, 1],
    ["1.25", 1.25],
    ["bogus", 1],
    ["-2", 1],
    ["10", 3],
  ])("reads %s as zoom factor %s", (stored, expected) => {
    expect(readZoomFactor(storage(stored))).toBe(expected);
  });
});

describe("useZoomShortcuts", () => {
  beforeEach(() => {
    vi.stubGlobal("isTauri", true);
    mocks.emit.mockClear();
    mocks.listeners.length = 0;
    mocks.commandListeners.length = 0;
    mocks.label = "main";
    mocks.setSettingValue.mockClear();
    mocks.stored = { values: {}, hasValues: new Set() };
    mocks.setZoom.mockClear();
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  const keydown = (init: KeyboardEventInit) =>
    window.dispatchEvent(
      new KeyboardEvent("keydown", { cancelable: true, ...init }),
    );

  it("applies the persisted factor on mount", () => {
    localStorage.setItem(ZOOM_STORAGE_KEY, "1.25");
    renderHook(() => useZoomShortcuts());
    expect(mocks.setZoom).toHaveBeenCalledWith(1.25);
  });

  it("takes the saved setting over this window's cached factor", async () => {
    localStorage.setItem(ZOOM_STORAGE_KEY, "1.25");
    mocks.stored = {
      values: { zoom_factor: 1.5 },
      hasValues: new Set(["zoom_factor"]),
    };
    renderHook(() => useZoomShortcuts());
    await waitFor(() => expect(mocks.setZoom).toHaveBeenLastCalledWith(1.5));
    expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("1.5");
    expect(mocks.setSettingValue).not.toHaveBeenCalled();
  });

  it("leaves overlay windows at their native size", () => {
    mocks.label = "floating-bar";
    localStorage.setItem(ZOOM_STORAGE_KEY, "1.5");
    renderHook(() => useZoomShortcuts());
    keydown({ key: "=", metaKey: true });
    expect(mocks.setZoom).not.toHaveBeenCalled();
  });

  it("follows the View menu's zoom commands", () => {
    renderHook(() => useZoomShortcuts());
    mocks.commandListeners[0]({ payload: "out" });
    expect(mocks.setZoom).toHaveBeenLastCalledWith(0.9);
  });

  it("zooms in with mod+= and saves and broadcasts it", () => {
    renderHook(() => useZoomShortcuts());
    keydown({ key: "=", metaKey: true });
    expect(mocks.setZoom).toHaveBeenLastCalledWith(1.1);
    expect(
      document.documentElement.style.getPropertyValue(ZOOM_CSS_VARIABLE),
    ).toBe("1.1");
    expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("1.1");
    expect(mocks.setSettingValue).toHaveBeenCalledWith("zoom_factor", 1.1);
    expect(mocks.emit).toHaveBeenCalledWith(ZOOM_CHANGED_EVENT, {
      factor: 1.1,
      source: "main",
      timestamp: expect.any(Number),
      sequence: 0,
    });
  });

  it.each([
    { stored: null, init: { key: "-", ctrlKey: true }, expected: 0.9 },
    {
      stored: "2",
      init: { key: "0", metaKey: true },
      expected: DEFAULT_ZOOM_FACTOR,
    },
  ])(
    "updates zoom from the $stored stored value",
    ({ stored, init, expected }) => {
      if (stored) {
        localStorage.setItem(ZOOM_STORAGE_KEY, stored);
      }
      renderHook(() => useZoomShortcuts());
      keydown(init);

      expect(mocks.setZoom).toHaveBeenLastCalledWith(expected);
      expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe(String(expected));
    },
  );

  it("ignores keys without a modifier and alt-combos", () => {
    renderHook(() => useZoomShortcuts());
    keydown({ key: "=" });
    keydown({ key: "=", metaKey: true, altKey: true });
    expect(mocks.setZoom).toHaveBeenCalledTimes(1);
  });

  it("follows zoom changes broadcast from other windows", () => {
    renderHook(() => useZoomShortcuts());
    mocks.listeners[0]({
      payload: { factor: 1.5, source: "note", timestamp: 1, sequence: 0 },
    });
    expect(mocks.setZoom).toHaveBeenLastCalledWith(1.5);
    expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("1.5");
    expect(mocks.emit).not.toHaveBeenCalled();
  });

  it("ignores its own broadcast echo", () => {
    renderHook(() => useZoomShortcuts());
    keydown({ key: "=", metaKey: true });
    const calls = mocks.setZoom.mock.calls.length;
    mocks.listeners[0]({
      payload: {
        factor: 0.5,
        source: "main",
        timestamp: Date.now(),
        sequence: 0,
      },
    });
    expect(mocks.setZoom).toHaveBeenCalledTimes(calls);
    expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("1.1");
  });

  it("ignores stale timestamps from other windows", () => {
    renderHook(() => useZoomShortcuts());
    keydown({ key: "=", metaKey: true });
    const calls = mocks.setZoom.mock.calls.length;
    mocks.listeners[0]({
      payload: {
        factor: 0.5,
        source: "note",
        timestamp: Date.now() - 60_000,
        sequence: 0,
      },
    });
    expect(mocks.setZoom).toHaveBeenCalledTimes(calls);
  });

  it("orders rapid same-millisecond changes by sequence", () => {
    vi.useFakeTimers();
    vi.setSystemTime(1000);
    try {
      renderHook(() => useZoomShortcuts());
      keydown({ key: "=", metaKey: true });
      keydown({ key: "=", metaKey: true });
      const payloads = mocks.emit.mock.calls.map((call) => {
        const payload = call[1] as { sequence: number; timestamp: number };
        return { sequence: payload.sequence, timestamp: payload.timestamp };
      });
      expect(payloads).toEqual([
        { sequence: 0, timestamp: 1000 },
        { sequence: 1, timestamp: 1000 },
      ]);

      mocks.listeners[0]({
        payload: {
          factor: 0.5,
          sequence: 0,
          source: "note",
          timestamp: 1000,
        },
      });
      mocks.listeners[0]({
        payload: {
          factor: 0.5,
          sequence: 1,
          source: "aaa",
          timestamp: 1000,
        },
      });
      expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("1.25");
      mocks.listeners[0]({
        payload: {
          factor: 0.5,
          sequence: 2,
          source: "note",
          timestamp: 1000,
        },
      });
      expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("0.5");
    } finally {
      vi.useRealTimers();
    }
  });

  it("accepts a later real timestamp after a same-millisecond burst", () => {
    renderHook(() => useZoomShortcuts());
    keydown({ key: "=", metaKey: true });
    keydown({ key: "=", metaKey: true });
    const calls = mocks.emit.mock.calls;
    const last = calls[calls.length - 1][1] as {
      timestamp: number;
    };
    expect(last.timestamp).toBeGreaterThan(0);
    mocks.listeners[0]({
      payload: {
        factor: 0.5,
        source: "note",
        timestamp: last.timestamp + 1,
        sequence: 0,
      },
    });
    expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("0.5");
  });

  it("breaks equal-timestamp ties by sequence then source", () => {
    renderHook(() => useZoomShortcuts());
    mocks.listeners[0]({
      payload: { factor: 1.5, source: "note", timestamp: 1, sequence: 0 },
    });
    mocks.listeners[0]({
      payload: { factor: 0.5, source: "aaa", timestamp: 1, sequence: 0 },
    });
    expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("1.5");
    mocks.listeners[0]({
      payload: { factor: 1.7, source: "zzz", timestamp: 1, sequence: 0 },
    });
    expect(localStorage.getItem(ZOOM_STORAGE_KEY)).toBe("1.7");
  });

  it("stops responding after unmount", () => {
    const { unmount } = renderHook(() => useZoomShortcuts());
    unmount();
    keydown({ key: "=", metaKey: true });
    expect(mocks.setZoom).toHaveBeenCalledTimes(1);
  });
});
