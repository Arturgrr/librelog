import { beforeEach, expect, it } from "vitest";

import { readLastScreen, saveLastScreen } from "./last-screen";

import type { Tab } from "~/store/zustand/tabs";

const tab = (input: object) =>
  ({ active: true, slotId: "slot", pinned: false, ...input }) as Tab;

beforeEach(() => localStorage.clear());

it("remembers the last screen, but not the settings opened over it", () => {
  saveLastScreen(tab({ type: "tag", tag: "client/aurora" }));
  saveLastScreen(tab({ type: "settings", state: { tab: "app" } }));
  expect(readLastScreen()).toEqual({ type: "tag", tag: "client/aurora" });
});

it("starts at home when what was saved can't be read", () => {
  localStorage.setItem("librelog.last-screen", "{");
  expect(readLastScreen()).toBeNull();
});
