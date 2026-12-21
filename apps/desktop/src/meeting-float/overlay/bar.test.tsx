import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { FloatingBarState } from "@anlg/plugin-windows";

import { FloatingBarOverlay } from "./bar";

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
          onToggleExpanded={vi.fn()}
          onHide={vi.fn()}
        />,
      );

      fireEvent.click(screen.getByRole("button", { name: /stop listening/i }));

      expect(onStop).toHaveBeenCalledOnce();
    },
  );

  it("expands to the live transcript and can collapse again", () => {
    const onToggleExpanded = vi.fn();

    const view = render(
      <FloatingBarOverlay
        state={state()}
        onStop={vi.fn()}
        onSetPaused={vi.fn()}
        onSetMicMuted={vi.fn()}
        onToggleExpanded={onToggleExpanded}
        onHide={vi.fn()}
      />,
    );

    const toggle = screen.getByRole("button", {
      name: "Expand live transcript",
    });
    fireEvent.click(toggle);
    expect(onToggleExpanded).toHaveBeenCalledWith(true);

    view.rerender(
      <FloatingBarOverlay
        state={state({ liveCaptionMinimized: false })}
        onStop={vi.fn()}
        onSetPaused={vi.fn()}
        onSetMicMuted={vi.fn()}
        onToggleExpanded={onToggleExpanded}
        onHide={vi.fn()}
      />,
    );

    screen.getByRole("button", { name: "Collapse live transcript" });
    expect(screen.getByText("Let's start.")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "Collapse live transcript" }),
    );
    expect(onToggleExpanded).toHaveBeenCalledWith(false);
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
        onToggleExpanded={vi.fn()}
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
      onToggleExpanded: vi.fn(),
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
