import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  listener: undefined as ((event: any) => void) | undefined,
  on: vi.fn(),
  toastInfo: vi.fn(),
  enhance: vi.fn(),
  tabsGetState: vi.fn(),
}));

vi.mock("@anlg/ui/components/ui/toast", () => ({
  toast: { info: mocks.toastInfo },
}));

vi.mock("~/services/enhancer", () => ({
  getEnhancerService: () => ({ on: mocks.on, enhance: mocks.enhance }),
}));

vi.mock("~/store/zustand/tabs", () => ({
  useTabs: { getState: mocks.tabsGetState },
}));

import { useAutoEnhance } from "./useAutoEnhance";

describe("useAutoEnhance", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.listener = undefined;
    mocks.on.mockImplementation((listener) => {
      mocks.listener = listener;
      return vi.fn();
    });
  });

  it("offers a brief summary when the automatic one was skipped for a short transcript", () => {
    renderHook(() =>
      useAutoEnhance({ type: "sessions", id: "session-1" } as any),
    );

    act(() => {
      mocks.listener?.({
        type: "auto-enhance-skipped",
        sessionId: "session-1",
        reason:
          "Transcript too short to summarize (120/160 characters minimum)",
        reasonCode: "transcript_too_short",
        wordCount: 20,
      });
    });

    mocks.enhance.mockResolvedValue({ type: "no_op" });
    mocks.toastInfo.mock.calls[0]?.[1].action.onClick();
    expect(mocks.enhance).toHaveBeenCalledWith("session-1", { short: true });
  });

  it.each([
    [{ type: "raw" }, { type: "enhanced", id: "note-1" }],
    [{ type: "transcript" }, null],
  ])(
    "does not pull a reader off the transcript when the auto summary starts (from %o)",
    (view, expected) => {
      const tab = { type: "sessions", id: "session-1", state: { view } };
      const updateSessionTabState = vi.fn();
      mocks.tabsGetState.mockReturnValue({
        tabs: [tab],
        updateSessionTabState,
      });
      renderHook(() => useAutoEnhance(tab as any));

      act(() => {
        mocks.listener?.({
          type: "auto-enhance-started",
          sessionId: "session-1",
          noteId: "note-1",
        });
      });

      if (expected) {
        expect(updateSessionTabState).toHaveBeenCalledWith(tab, {
          view: expected,
        });
      } else {
        expect(updateSessionTabState).not.toHaveBeenCalled();
      }
    },
  );
});
