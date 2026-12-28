import { beforeEach, expect, it, vi } from "vitest";

vi.mock("~/session/queries/folders", () => ({
  loadFolderPaths: async () => ["Client", "Client/Aurora Two"],
}));

import { readLastScreen, saveLastScreen } from "./last-screen";

import { useFolderSelection } from "~/folders/selection";
import type { Tab } from "~/store/zustand/tabs";

const tab = (input: object) =>
  ({ active: true, slotId: "slot", pinned: false, ...input }) as Tab;

beforeEach(() => localStorage.clear());

it("remembers the last screen, but not the settings opened over it", () => {
  saveLastScreen(tab({ type: "contacts", state: { selected: "ana" } }));
  saveLastScreen(tab({ type: "settings", state: { tab: "app" } }));
  expect(readLastScreen()).toEqual({
    type: "contacts",
    state: { selected: "ana" },
  });
});

it("opens the folder a tag became when the last screen was its page", async () => {
  localStorage.setItem(
    "librelog.last-screen",
    JSON.stringify({ type: "tag", id: "client/aurora-two" }),
  );
  expect(readLastScreen()).toEqual({ type: "folders" });
  await vi.waitFor(() =>
    expect(useFolderSelection.getState().selectedPath).toBe(
      "Client/Aurora Two",
    ),
  );
});

it("starts at home when what was saved can't be read", () => {
  localStorage.setItem("librelog.last-screen", "{");
  expect(readLastScreen()).toBeNull();
});
