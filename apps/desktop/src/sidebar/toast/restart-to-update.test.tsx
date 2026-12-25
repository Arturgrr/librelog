import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  config: {} as Record<string, unknown>,
  tasks: {} as Record<string, { status: string }>,
  flushEditors: vi.fn(),
  message: vi.fn(),
  dismiss: vi.fn(),
}));

vi.mock("@anlg/ui/components/ui/toast", () => ({
  toast: { message: mocks.message, dismiss: mocks.dismiss },
}));
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) => mocks.config[key],
}));
vi.mock("~/shared/self-update", () => ({ canSelfUpdate: () => true }));
vi.mock("~/db/write-queue", () => ({
  flushDatabaseWritesWithin: async () => undefined,
}));
vi.mock("~/ai/contexts", () => ({
  useAITask: (select: (state: { tasks: object }) => unknown) =>
    select({ tasks: mocks.tasks }),
}));
vi.mock("~/session/editor-activity", () => ({
  flushAllCanonicalSessionEditors: mocks.flushEditors,
}));
vi.mock("~/shared/note-window-flush", () => ({
  flushNoteWindowsWithin: async () => undefined,
}));
vi.mock("~/store/zustand/listener/instance", async () => {
  const { createStore } = await import("zustand/vanilla");
  return {
    listenerStore: createStore(() => ({
      live: { status: "inactive", loading: false },
      batch: {},
    })),
  };
});

import { useRestartToUpdate } from "./restart-to-update";

import { useDictationStatus } from "~/dictation/state";
import type { DesktopUpdateControl } from "~/main/update-banner";
import { listenerStore } from "~/store/zustand/listener/instance";

const installUpdate = vi.fn();
const ready: DesktopUpdateControl = {
  status: "ready",
  version: "0.25.0",
  progress: null,
  errorMessage: null,
  downloadStarting: false,
  installing: false,
  downloadUpdate: vi.fn(),
  installUpdate,
};

const wait = (seconds: number) =>
  act(() => vi.advanceTimersByTimeAsync(seconds * 1_000));

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  mocks.tasks = {};
  mocks.config = { restart_to_update: true, automatic_updates: true };
  useDictationStatus.setState({ phase: "idle", capturing: false, pending: 0 });
  listenerStore.setState({
    live: { status: "inactive", loading: false },
  } as never);
});
afterEach(() => {
  // A hook left mounted would count again in the next test.
  cleanup();
  vi.useRealTimers();
});

describe("useRestartToUpdate", () => {
  it("restarts once the countdown ends", async () => {
    const { result } = renderHook(() => useRestartToUpdate(ready));
    expect(result.current).toBe(true);
    await wait(29);
    expect(installUpdate).not.toHaveBeenCalled();
    await wait(2);
    expect(mocks.flushEditors).toHaveBeenCalled();
    expect(installUpdate).toHaveBeenCalledTimes(1);
    await wait(60);
    expect(installUpdate).toHaveBeenCalledTimes(1);
  });

  it("waits for a summary being written", async () => {
    mocks.tasks = { "note-1-enhance": { status: "generating" } };
    const { result } = renderHook(() => useRestartToUpdate(ready));
    await wait(60);
    expect(result.current).toBe(false);
    expect(installUpdate).not.toHaveBeenCalled();
  });

  it("stays when the person says not now", async () => {
    const { result } = renderHook(() => useRestartToUpdate(ready));
    act(() => mocks.message.mock.calls[0][1].action.onClick());
    expect(result.current).toBe(false);
    await wait(60);
    expect(installUpdate).not.toHaveBeenCalled();
  });

  it("waits for a dictation and a meeting, then counts from the start", async () => {
    const { result } = renderHook(() => useRestartToUpdate(ready));
    await wait(20);
    act(() => useDictationStatus.setState({ capturing: true }));
    await wait(60);
    expect(result.current).toBe(false);
    act(() => {
      useDictationStatus.setState({ capturing: false });
      listenerStore.setState({
        live: { status: "active", loading: false },
      } as never);
    });
    await wait(60);
    expect(installUpdate).not.toHaveBeenCalled();
    act(() =>
      listenerStore.setState({
        live: { status: "inactive", loading: false },
      } as never),
    );
    await wait(29);
    expect(installUpdate).not.toHaveBeenCalled();
    await wait(2);
    expect(installUpdate).toHaveBeenCalledTimes(1);
  });

  it("does nothing unless turned on", async () => {
    mocks.config = { restart_to_update: false, automatic_updates: true };
    renderHook(() => useRestartToUpdate(ready));
    await wait(60);
    expect(mocks.message).not.toHaveBeenCalled();
    expect(installUpdate).not.toHaveBeenCalled();
  });
});
