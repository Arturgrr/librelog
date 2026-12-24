import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { FloatingBarState } from "@anlg/plugin-windows";

import {
  FloatingBarOverlay,
  PEEK_CLOSE_DELAY_MS,
  PEEK_OPEN_DELAY_MS,
} from "./bar";

vi.mock("@anlg/ui/components/ui/dancing-sticks", () => ({
  DancingSticks: ({ amplitude }: { amplitude: number }) => (
    <span data-testid="waveform" data-amplitude={amplitude} />
  ),
}));

function state(overrides: Partial<FloatingBarState> = {}): FloatingBarState {
  return {
    amplitude: 0.4,
    title: "Weekly sync",
    status: "recording",
    colorScheme: "light",
    opacity: 0.78,
    liveCaptionOpacity: 0.3,
    liveCaptionWidth: 440,
    liveCaptionLineCount: 1,
    liveCaptionPosition: "topCenter",
    liveCaptionMinimized: true,
    liveCaptionToggleVisible: true,
    paused: false,
    micMuted: false,
    micMutedByYou: false,
    transcriptBubbles: [
      {
        id: "1",
        speakerLabel: "Ada",
        text: "Let's start.",
        isSelf: false,
        isFinal: true,
        startMs: 0,
        endMs: 1200,
        overlapsPrevious: false,
        overlapsNext: false,
      },
    ],
    ...overrides,
  };
}

describe("FloatingBarOverlay", () => {
  afterEach(() => {
    cleanup();
  });

  it.each(["recording", "reconnecting", "error"] as const)(
    "stops listening while %s",
    (status) => {
      const onStop = vi.fn();

      render(
        <FloatingBarOverlay
          state={state({ status })}
          onStop={onStop}
          onSetPaused={vi.fn()}
          onSetMicMuted={vi.fn()}
          onPeek={vi.fn()}
          onTogglePinned={vi.fn()}
          onHide={vi.fn()}
        />,
      );

      fireEvent.click(screen.getByRole("button", { name: /stop listening/i }));

      expect(onStop).toHaveBeenCalledOnce();
    },
  );

  it("pins the live transcript open and unpins it", () => {
    const onTogglePinned = vi.fn();

    const view = render(
      <FloatingBarOverlay
        state={state()}
        onStop={vi.fn()}
        onSetPaused={vi.fn()}
        onSetMicMuted={vi.fn()}
        onPeek={vi.fn()}
        onTogglePinned={onTogglePinned}
        onHide={vi.fn()}
      />,
    );

    const toggle = screen.getByRole("button", {
      name: "Keep live transcript open",
    });
    fireEvent.click(toggle);
    expect(onTogglePinned).toHaveBeenCalledWith(true);

    view.rerender(
      <FloatingBarOverlay
        state={state({ liveCaptionMinimized: false })}
        onStop={vi.fn()}
        onSetPaused={vi.fn()}
        onSetMicMuted={vi.fn()}
        onPeek={vi.fn()}
        onTogglePinned={onTogglePinned}
        onHide={vi.fn()}
      />,
    );

    screen.getByRole("button", { name: "Unpin live transcript" });
    expect(screen.getByText("Let's start.")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "Unpin live transcript" }),
    );
    expect(onTogglePinned).toHaveBeenCalledWith(false);
  });

  it("opens the transcript while the pointer rests on the bar", () => {
    vi.useFakeTimers();
    try {
      const onPeek = vi.fn();
      const props = {
        onStop: vi.fn(),
        onSetPaused: vi.fn(),
        onSetMicMuted: vi.fn(),
        onPeek,
        onTogglePinned: vi.fn(),
        onHide: vi.fn(),
      };
      const view = render(<FloatingBarOverlay state={state()} {...props} />);
      const bar = view.container.firstElementChild!;

      // Only crossing it opens nothing.
      fireEvent.mouseEnter(bar);
      vi.advanceTimersByTime(PEEK_OPEN_DELAY_MS - 50);
      fireEvent.mouseLeave(bar);
      vi.advanceTimersByTime(1000);
      expect(onPeek).not.toHaveBeenCalled();

      fireEvent.mouseEnter(bar);
      vi.advanceTimersByTime(PEEK_OPEN_DELAY_MS);
      expect(onPeek.mock.calls).toEqual([[true]]);

      view.rerender(
        <FloatingBarOverlay
          state={state({ liveCaptionPeek: true })}
          {...props}
        />,
      );
      expect(screen.getByText("Let's start.")).toBeTruthy();
      expect(
        screen
          .getByRole("button", { name: "Keep live transcript open" })
          .getAttribute("aria-pressed"),
      ).toBe("false");

      // A slip off the edge does not close it.
      fireEvent.mouseLeave(bar);
      vi.advanceTimersByTime(PEEK_CLOSE_DELAY_MS - 50);
      fireEvent.mouseEnter(bar);
      vi.advanceTimersByTime(1000);
      expect(onPeek).toHaveBeenCalledOnce();

      fireEvent.mouseLeave(bar);
      vi.advanceTimersByTime(PEEK_CLOSE_DELAY_MS);
      expect(onPeek).toHaveBeenLastCalledWith(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens nothing without a live transcript", () => {
    vi.useFakeTimers();
    try {
      const onPeek = vi.fn();
      const view = render(
        <FloatingBarOverlay
          state={state({ liveCaptionToggleVisible: false })}
          onStop={vi.fn()}
          onSetPaused={vi.fn()}
          onSetMicMuted={vi.fn()}
          onPeek={onPeek}
          onTogglePinned={vi.fn()}
          onHide={vi.fn()}
        />,
      );
      fireEvent.mouseEnter(view.container.firstElementChild!);
      vi.advanceTimersByTime(1000);
      expect(onPeek).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("turns itself off without stopping the recording", () => {
    const onStop = vi.fn();
    const onHide = vi.fn();

    render(
      <FloatingBarOverlay
        state={state()}
        onStop={onStop}
        onSetPaused={vi.fn()}
        onSetMicMuted={vi.fn()}
        onPeek={vi.fn()}
        onTogglePinned={vi.fn()}
        onHide={onHide}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Hide floating bar" }));

    expect(onHide).toHaveBeenCalledOnce();
    expect(onStop).not.toHaveBeenCalled();
  });

  it("pauses the recording and mutes your microphone, showing each state", () => {
    const onSetPaused = vi.fn();
    const onSetMicMuted = vi.fn();
    const props = {
      onStop: vi.fn(),
      onSetPaused,
      onSetMicMuted,
      onPeek: vi.fn(),
      onTogglePinned: vi.fn(),
      onHide: vi.fn(),
    };
    const view = render(<FloatingBarOverlay state={state()} {...props} />);

    fireEvent.click(screen.getByRole("button", { name: "Pause recording" }));
    fireEvent.click(
      screen.getByRole("button", { name: "Mute your microphone" }),
    );
    expect(onSetPaused).toHaveBeenCalledWith(true);
    expect(onSetMicMuted).toHaveBeenCalledWith(true);

    view.rerender(
      <FloatingBarOverlay
        state={state({ paused: true, micMuted: true, micMutedByYou: true })}
        {...props}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Resume recording" }));
    fireEvent.click(
      screen.getByRole("button", { name: "Unmute your microphone" }),
    );
    expect(onSetPaused).toHaveBeenLastCalledWith(false);
    expect(onSetMicMuted).toHaveBeenLastCalledWith(false);
  });
});
