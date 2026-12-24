import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { FloatingActionButton } from "./index";

import type { Tab } from "~/store/zustand/tabs";
import type { EditorView } from "~/store/zustand/tabs/schema";

const hoisted = vi.hoisted(() => ({
  sendEvent: vi.fn(),
}));

vi.mock("~/shared/chat-cta", () => ({
  ChatCTA: () => (
    <button type="button" onClick={() => hoisted.sendEvent({ type: "OPEN" })}>
      Ask Librelog anything
    </button>
  ),
}));

const pointerMove = (screenX: number) =>
  new MouseEvent("pointermove", { bubbles: true, screenX });

describe("FloatingActionButton", () => {
  const tab = {
    type: "sessions",
    id: "session-1",
    active: true,
    pinned: false,
    slotId: "slot-1",
    state: { view: null, autoStart: null },
  } as Extract<Tab, { type: "sessions" }>;

  const renderFloatingActionButton = (
    props: Partial<React.ComponentProps<typeof FloatingActionButton>> = {},
  ) =>
    render(
      <FloatingActionButton
        currentView={{ type: "raw" } as EditorView}
        tab={tab}
        {...props}
      />,
    );

  beforeEach(() => {
    hoisted.sendEvent.mockClear();
  });

  afterEach(() => {
    cleanup();
  });

  it("always renders the chat FAB", () => {
    renderFloatingActionButton();

    expect(
      screen.getByRole("button", { name: "Ask Librelog anything" }),
    ).not.toBeNull();
  });

  it("hides while the note is being typed in and comes back on a pause or a mouse move", () => {
    vi.useFakeTimers();
    try {
      render(
        <div data-chat-floating-anchor>
          <div data-session-surface>
            <div contentEditable="true" data-testid="editor" />
          </div>
          <FloatingActionButton
            currentView={{ type: "raw" } as EditorView}
            tab={tab}
          />
        </div>,
      );
      const editor = screen.getByTestId("editor");
      const bar = screen.getByRole("button").closest(".peer\\/session-fab")!;
      const isHidden = () => bar.classList.contains("opacity-0");

      fireEvent.keyDown(editor, { key: "s", metaKey: true });
      expect(isHidden()).toBe(false);

      fireEvent.keyDown(editor, { key: "a" });
      expect(isHidden()).toBe(true);
      act(() => void vi.advanceTimersByTime(1_500));
      expect(isHidden()).toBe(false);

      fireEvent.keyDown(editor, { key: "b" });
      fireEvent(editor, pointerMove(10));
      expect(isHidden()).toBe(true);
      fireEvent(editor, pointerMove(11));
      expect(isHidden()).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps chat for states that used to show other FAB actions", () => {
    const cases: Array<
      Partial<React.ComponentProps<typeof FloatingActionButton>>
    > = [
      { allowListening: false },
      { audioExists: true, currentView: { type: "transcript" } },
      { currentView: { type: "enhanced", id: "note-1" } },
      { skipReason: "Not enough words recorded (3/5 minimum)" },
    ];

    for (const props of cases) {
      const view = renderFloatingActionButton(props);

      expect(
        screen.getByRole("button", { name: "Ask Librelog anything" }),
      ).not.toBeNull();
      expect(
        screen.queryByRole("button", { name: "Start listening" }),
      ).toBeNull();
      expect(
        screen.queryByRole("button", { name: "Generate summary" }),
      ).toBeNull();
      expect(screen.queryByRole("status")).toBeNull();

      view.unmount();
    }
  });

  it("keeps a selection slot stacked above the chat FAB", () => {
    renderFloatingActionButton();

    const slot = document.querySelector("[data-session-fab-selection]");
    const stack = slot?.parentElement;

    expect(stack?.className).toContain("flex-col-reverse");
    expect(stack?.className).toContain("bottom-3");
    expect(slot?.className).toContain("mb-2");
  });

  it("opens chat from the FAB", () => {
    renderFloatingActionButton();

    fireEvent.click(
      screen.getByRole("button", { name: "Ask Librelog anything" }),
    );

    expect(hoisted.sendEvent).toHaveBeenCalledWith({ type: "OPEN" });
  });
});
