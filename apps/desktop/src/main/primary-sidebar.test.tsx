import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  expanded: true,
  toggleExpanded: vi.fn(),
  newNote: vi.fn(),
  record: vi.fn(),
  search: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));
vi.mock("~/contexts/shell", () => ({
  useShell: () => ({
    leftsidebar: {
      expanded: mocks.expanded,
      toggleExpanded: mocks.toggleExpanded,
    },
  }),
}));
vi.mock("~/shared/hooks/useWindowControlsGutter", async (original) => ({
  ...(await original<
    typeof import("~/shared/hooks/useWindowControlsGutter")
  >()),
  useWindowControlsGutter: () => false,
}));
vi.mock("~/screen-history/indicator", () => ({
  ScreenHistoryIndicator: () => null,
}));
vi.mock("./folder-tree", () => ({ FolderTree: () => null }));
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) => (key === "home_screen" ? "tasks" : false),
}));
vi.mock("~/shared/open-note-dialog", () => ({
  useOpenNoteDialog: () => ({ open: mocks.search }),
}));
vi.mock("~/shared/useNewNote", () => ({
  useNewNote: () => mocks.newNote,
  useNewNoteAndListen: () => mocks.record,
}));
vi.mock("~/tasks/queries", () => ({ useDueTaskCount: () => 4 }));

import { PrimarySidebar } from "./primary-sidebar";

import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";

const button = (name: string) => screen.getByRole("button", { name });

beforeEach(() => {
  mocks.expanded = true;
  useTabs.setState({ tabs: [], currentTab: null });
  useTabs.getState().openNew({ type: "empty" });
});
afterEach(cleanup);

it("opens a screen, and marks where the person is", () => {
  render(<PrimarySidebar />);
  // Tasks is the home, so it is what the first screen shows.
  expect(
    screen.getByRole("button", { name: /^Tasks/ }).getAttribute("aria-current"),
  ).toBe("page");

  useSidebarNotes.getState().setView("mine", "Clients");
  fireEvent.click(button("Contacts"));
  expect(useTabs.getState().currentTab?.type).toBe("contacts");
  expect(button("Contacts").getAttribute("aria-current")).toBe("page");
  // Out of the folder, the notes list stops being only the folder's.
  expect(useSidebarNotes.getState().folderFilter).toBeNull();
});

it("keeps every action when collapsed to icons", () => {
  mocks.expanded = false;
  render(<PrimarySidebar />);
  fireEvent.click(button("Search"));
  fireEvent.click(button("New note"));
  fireEvent.click(button("Record a meeting"));
  fireEvent.click(button("Show sidebar"));
  expect(mocks.search).toHaveBeenCalledOnce();
  expect(mocks.newNote).toHaveBeenCalledOnce();
  expect(mocks.record).toHaveBeenCalledOnce();
  expect(mocks.toggleExpanded).toHaveBeenCalledOnce();
  expect(button("Settings")).toBeTruthy();
});
