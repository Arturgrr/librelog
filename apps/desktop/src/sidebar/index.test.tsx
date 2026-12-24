import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  currentTab: { type: "empty" } as { type: string },
  home: "tasks",
}));

vi.mock("~/store/zustand/tabs", () => ({
  useTabs: (
    selector: (state: { currentTab: typeof mocks.currentTab }) => unknown,
  ) => selector({ currentTab: mocks.currentTab }),
}));
vi.mock("~/shared/home-screen", () => ({ useHomeScreen: () => mocks.home }));
vi.mock("./notes-list", () => ({ NotesNav: () => <p>notes</p> }));
vi.mock("./settings", () => ({ SettingsNav: () => <p>settings</p> }));
vi.mock("./contacts", () => ({ ContactsNav: () => <p>contacts</p> }));
vi.mock("./templates", () => ({ TemplatesNav: () => <p>templates</p> }));
vi.mock("./automations", () => ({ AutomationsNav: () => <p>automations</p> }));
vi.mock("./dictations", () => ({ DictationsNav: () => <p>dictations</p> }));
vi.mock("./captures", () => ({ CapturesNav: () => <p>captures</p> }));

import { LeftSidebar } from "./index";

beforeEach(() => {
  mocks.home = "tasks";
});
afterEach(cleanup);

it.each([
  ["sessions", "notes"],
  ["tag", "notes"],
  ["folders", "notes"],
  ["settings", "settings"],
  ["contacts", "contacts"],
  ["templates", "templates"],
  ["automations", "automations"],
  ["dictations", "dictations"],
  ["captures", "captures"],
])("shows beside %s the list of %s", (type, list) => {
  mocks.currentTab = { type };
  const { container } = render(<LeftSidebar />);
  expect(container.textContent).toBe(list);
});

it("shows the notes beside the home only when the notes are the home", () => {
  mocks.currentTab = { type: "empty" };
  const { container, rerender } = render(<LeftSidebar />);
  expect(container.textContent).toBe("");
  mocks.home = "notes";
  rerender(<LeftSidebar />);
  expect(screen.getByText("notes")).toBeTruthy();
});
