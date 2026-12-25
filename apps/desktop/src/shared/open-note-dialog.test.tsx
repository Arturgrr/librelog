import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  openCurrent: vi.fn(),
  openNew: vi.fn(),
  onOpenChange: vi.fn(),
  sessions: [] as Array<{
    id: string;
    title: string;
    created_at: string;
  }>,
  semanticReady: false,
  searchByMeaning: vi.fn(),
  changeShortcut: vi.fn(),
}));

vi.mock("~/shared/command-palette/actions", async (importOriginal) => ({
  ...(await importOriginal<
    typeof import("~/shared/command-palette/actions")
  >()),
  useCommandActions: () => [
    {
      id: "shortcut:meeting-shortcut",
      label: "Change shortcut: Meeting shortcut",
      keywords: "keyboard hotkey",
      icon: () => null,
      hint: "Meetings",
      run: mocks.changeShortcut,
    },
  ],
}));

vi.mock("~/search/semantic", () => ({
  useSemanticSearchReady: () => mocks.semanticReady,
  searchByMeaning: mocks.searchByMeaning,
}));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));

vi.mock("~/annotate/system", () => ({
  annotateAvailable: () => false,
  annotateSupported: () => false,
}));

vi.mock("~/capture/system", () => ({
  captureAvailable: () => false,
}));

vi.mock("~/session/queries", () => ({
  useSessionSummaries: () => mocks.sessions,
}));

vi.mock("~/store/zustand/tabs", () => {
  const state = {
    openCurrent: mocks.openCurrent,
    openNew: mocks.openNew,
    recentlyOpenedSessionIds: [],
    tabs: [],
    updateSessionTabState: vi.fn(),
  };
  return {
    useTabs: Object.assign(
      (selector: (value: typeof state) => unknown) => selector(state),
      { getState: () => state },
    ),
  };
});

import { OpenNoteDialog } from "./open-note-dialog";

import { takePendingTranscriptJump } from "~/session/chapters/jump";

function renderDialog(mode: "search" | "commands" = "search") {
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <OpenNoteDialog open mode={mode} onOpenChange={mocks.onOpenChange} />
    </QueryClientProvider>,
  );
}

describe("OpenNoteDialog", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.sessions = [];
    mocks.semanticReady = false;
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as typeof ResizeObserver;
    Element.prototype.scrollIntoView = vi.fn();
  });

  afterEach(cleanup);

  it("closes through the shared dialog escape behavior", () => {
    renderDialog();

    fireEvent.keyDown(document, { key: "Escape" });

    expect(mocks.onOpenChange).toHaveBeenCalledWith(false);
  });

  it("opens a local note from All Notes", () => {
    mocks.sessions = [
      {
        id: "local-session",
        title: "Owned canonical note",
        created_at: "2026-07-15T09:00:00.000Z",
      },
    ];

    renderDialog();

    expect(
      screen.getByRole("dialog", { name: "Search notes and pages..." }),
    ).toBeTruthy();
    expect(
      document.querySelector("[data-open-note-dialog-drag-region]"),
    ).toBeTruthy();
    expect(screen.getByText("All Notes")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("option", { name: "Owned canonical note" }),
    );

    expect(mocks.onOpenChange).toHaveBeenCalledWith(false);
    expect(mocks.openCurrent).toHaveBeenCalledWith({
      type: "sessions",
      id: "local-session",
    });
  });

  it("shows top-level pages when the query is empty", () => {
    renderDialog();

    expect(screen.getByText("Go to")).toBeTruthy();
    expect(screen.getByRole("option", { name: "Contacts" })).toBeTruthy();
    expect(screen.getByRole("option", { name: "Settings" })).toBeTruthy();
    expect(screen.queryByRole("option", { name: "Transcription" })).toBeNull();
  });

  it("opens a matching page from the global navigator", () => {
    renderDialog();

    fireEvent.change(screen.getByPlaceholderText("Search notes and pages..."), {
      target: { value: "contact" },
    });
    fireEvent.click(screen.getByRole("option", { name: "Contacts" }));

    expect(mocks.onOpenChange).toHaveBeenCalledWith(false);
    expect(mocks.openNew).toHaveBeenCalledWith({ type: "contacts" });
  });

  it("opens a matching settings sub-page", () => {
    renderDialog();

    fireEvent.change(screen.getByPlaceholderText("Search notes and pages..."), {
      target: { value: "transcription" },
    });
    fireEvent.click(screen.getByRole("option", { name: /Transcription/ }));

    expect(mocks.openNew).toHaveBeenCalledWith({
      type: "settings",
      state: { tab: "transcription" },
    });
  });

  it("runs an app action from the command palette", () => {
    renderDialog("commands");

    fireEvent.change(
      screen.getByPlaceholderText("Search actions, notes and pages..."),
      { target: { value: "meeting shortcut" } },
    );
    fireEvent.click(
      screen.getByRole("option", { name: /Change shortcut: Meeting shortcut/ }),
    );

    expect(mocks.changeShortcut).toHaveBeenCalled();
    expect(mocks.onOpenChange).toHaveBeenCalledWith(false);
  });

  it("shows an empty state when no pages or notes match", () => {
    renderDialog();

    fireEvent.change(screen.getByPlaceholderText("Search notes and pages..."), {
      target: { value: "zzzz" },
    });

    expect(screen.getByText("No results found.")).toBeTruthy();
  });

  it("opens a meeting found by meaning on its transcript and jumps once the transcript mounts", async () => {
    mocks.semanticReady = true;
    mocks.searchByMeaning.mockResolvedValue({
      meetings: [
        {
          id: "meeting-1",
          title: "Pricing review",
          passages: [
            { source: "transcript", start_ms: 754_000, excerpt: "the plan" },
          ],
        },
      ],
    });
    renderDialog();

    fireEvent.change(screen.getByPlaceholderText("Search notes and pages..."), {
      target: { value: "cost of the plan" },
    });
    fireEvent.click(
      await waitFor(() => screen.getByRole("option", { name: /Pricing/ }), {
        timeout: 2_000,
      }),
    );

    expect(mocks.openCurrent).toHaveBeenCalledWith({
      type: "sessions",
      id: "meeting-1",
      state: { view: { type: "transcript" }, autoStart: null },
    });
    const jump = vi.fn(() => true);
    takePendingTranscriptJump("meeting-1", jump);
    expect(jump).toHaveBeenCalledWith(754_000);
  });
});
