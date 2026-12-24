import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

vi.mock("~/settings/hydration-boundary", () => ({
  SettingsHydrationBoundary: ({ children }: { children: React.ReactNode }) =>
    children,
}));
vi.mock("./appearance", () => ({
  SettingsAppearance: () => <p data-setting-id="interface-size">Appearance</p>,
}));
vi.mock("~/shared/main", () => ({
  StandardContentWrapper: ({ children }: { children: React.ReactNode }) =>
    children,
}));

import { TabContentSettings } from "./index";
import { revealSetting } from "./links";

import { createSettingsTab } from "~/store/zustand/tabs/test-utils";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("scrolls to the setting a search or a link chose and highlights it", () => {
  vi.useFakeTimers();
  Element.prototype.scrollIntoView = vi.fn();
  vi.stubGlobal("CSS", { escape: (id: string) => id });
  render(
    <TabContentSettings
      tab={createSettingsTab({ state: { tab: "appearance" } })}
    />,
  );
  act(() => revealSetting("interface-size"));
  act(() => vi.advanceTimersByTime(200));
  const row = screen.getByText("Appearance");
  expect(row.hasAttribute("data-setting-highlighted")).toBe(true);
  act(() => vi.advanceTimersByTime(2_000));
  expect(row.hasAttribute("data-setting-highlighted")).toBe(false);
});
