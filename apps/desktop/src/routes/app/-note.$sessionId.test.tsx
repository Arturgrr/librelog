import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { resetTabsStore } from "~/store/zustand/tabs/test-utils";

const mocks = vi.hoisted(() => ({
  attachLiveSession: vi.fn(),
  chatMode: "FloatingClosed" as
    | "FloatingClosed"
    | "FloatingOpen"
    | "RightPanelOpen",
  close: vi.fn(),
  closeRequested: undefined as (() => Promise<void>) | undefined,
  destroy: vi.fn(),
  flushEditors: vi.fn(),
  flushWrites: vi.fn(() => Promise.resolve()),
  session: null as { id: string } | null,
  listenerState: {
    attachLiveSession: vi.fn(),
    live: {
      eventUnlistenersBySession: {} as Record<string, (() => void)[]>,
    },
  },
  sendEvent: vi.fn(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    close: mocks.close,
    destroy: mocks.destroy,
    onCloseRequested: (handler: () => Promise<void>) => {
      mocks.closeRequested = handler;
      return Promise.resolve(() => {});
    },
  }),
}));

vi.mock("~/shared/note-window-flush", () => ({
  saveNoteWindowOnAppExit: () => Promise.resolve(() => {}),
}));

vi.mock("~/session/editor-activity", () => ({
  flushAllCanonicalSessionEditors: mocks.flushEditors,
}));

vi.mock("~/db/write-queue", () => ({
  flushDatabaseWritesWithin: mocks.flushWrites,
}));

vi.mock("~/session/queries", () => ({
  useSession: () => mocks.session,
}));

vi.mock("~/contexts/shell", () => ({
  useShell: () => ({
    chat: {
      mode: mocks.chatMode,
      sendEvent: mocks.sendEvent,
    },
  }),
}));

vi.mock("~/stt/contexts", () => ({
  useListener: (selector: (state: typeof mocks.listenerState) => unknown) =>
    selector(mocks.listenerState),
}));

import {
  useAttachStandaloneNoteToLiveSession,
  useCloseStandaloneNoteWindowOnEscape,
  useCloseStandaloneNoteWindowWhenDeleted,
  useSaveStandaloneNoteOnClose,
  useStandaloneNoteTab,
} from "./note.$sessionId";

import { useTabs } from "~/store/zustand/tabs";

describe("standalone note window route", () => {
  beforeEach(() => {
    mocks.listenerState.attachLiveSession = mocks.attachLiveSession;
    mocks.listenerState.live.eventUnlistenersBySession = {};
    mocks.chatMode = "FloatingClosed";
    mocks.attachLiveSession.mockClear();
    mocks.close.mockClear();
    mocks.closeRequested = undefined;
    mocks.destroy.mockClear();
    mocks.flushEditors.mockClear();
    mocks.session = null;
    mocks.sendEvent.mockClear();
    resetTabsStore();
  });

  afterEach(() => {
    vi.useRealTimers();
    cleanup();
  });

  it("closes the standalone note window on escape", () => {
    vi.useFakeTimers();
    renderHook(() => useCloseStandaloneNoteWindowOnEscape());

    const event = dispatchKeyDown("Escape");
    act(() => vi.runOnlyPendingTimers());

    expect(event.defaultPrevented).toBe(true);
    expect(mocks.close).toHaveBeenCalledTimes(1);
  });

  it("closes chat before closing the standalone note window", () => {
    vi.useFakeTimers();
    mocks.chatMode = "FloatingOpen";
    renderHook(() => useCloseStandaloneNoteWindowOnEscape());

    const event = dispatchKeyDown("Escape");
    act(() => vi.runOnlyPendingTimers());

    expect(event.defaultPrevented).toBe(true);
    expect(mocks.sendEvent).toHaveBeenCalledWith({ type: "CLOSE" });
    expect(mocks.close).not.toHaveBeenCalled();
  });

  it("lets an overlay consume escape before closing chat", () => {
    vi.useFakeTimers();
    mocks.chatMode = "FloatingOpen";
    const overlay = document.createElement("button");
    overlay.addEventListener("keydown", (event) => event.preventDefault());
    document.body.append(overlay);
    renderHook(() => useCloseStandaloneNoteWindowOnEscape());

    const event = dispatchKeyDown("Escape", overlay);
    act(() => vi.runOnlyPendingTimers());
    overlay.remove();

    expect(event.defaultPrevented).toBe(true);
    expect(mocks.sendEvent).not.toHaveBeenCalled();
    expect(mocks.close).not.toHaveBeenCalled();
  });

  it("closes only after the note's unsaved edits reach the database", async () => {
    let finishWrites = () => {};
    mocks.flushWrites.mockImplementationOnce(
      () => new Promise<void>((resolve) => (finishWrites = resolve)),
    );
    renderHook(() => useSaveStandaloneNoteOnClose());
    await waitFor(() => expect(mocks.closeRequested).toBeDefined());

    let closed = false;
    const closing = mocks.closeRequested!().then(() => (closed = true));
    await Promise.resolve();

    expect(mocks.flushEditors).toHaveBeenCalled();
    expect(closed).toBe(false);
    finishWrites();
    await closing;
    expect(closed).toBe(true);
  });

  it("closes the window once its note is deleted, not while it loads", () => {
    const { rerender } = renderHook(() =>
      useCloseStandaloneNoteWindowWhenDeleted("session-1"),
    );
    expect(mocks.destroy).not.toHaveBeenCalled();

    mocks.session = { id: "session-1" };
    rerender();
    mocks.session = null;
    rerender();

    expect(mocks.destroy).toHaveBeenCalled();
  });

  it("returns the subscribed standalone note tab after tab state updates", async () => {
    const { result } = renderHook(() => useStandaloneNoteTab("session-1"));

    await waitFor(() => {
      expect(useTabs.getState().tabs).toHaveLength(1);
    });

    const tab = useTabs.getState().tabs[0];
    expect(tab).toMatchObject({
      active: true,
      id: "session-1",
      type: "sessions",
    });

    act(() => {
      useTabs.getState().updateSessionTabState(tab, {
        autoStart: null,
        view: { type: "raw" },
      });
    });

    expect(result.current.state.view).toEqual({ type: "raw" });
  });

  it("reattaches after standalone live session events are removed", () => {
    const { rerender } = renderHook(() =>
      useAttachStandaloneNoteToLiveSession("session-1"),
    );
    expect(mocks.attachLiveSession).toHaveBeenCalledTimes(1);

    mocks.listenerState.live.eventUnlistenersBySession = {
      "session-1": [vi.fn()],
    };
    rerender();
    expect(mocks.attachLiveSession).toHaveBeenCalledTimes(1);

    mocks.listenerState.live.eventUnlistenersBySession = {};
    rerender();
    expect(mocks.attachLiveSession).toHaveBeenCalledTimes(2);
  });
});

function dispatchKeyDown(key: string, target: EventTarget = window) {
  const event = new KeyboardEvent("keydown", {
    bubbles: true,
    cancelable: true,
    key,
  });
  target.dispatchEvent(event);
  return event;
}
