import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  setSettingValue: vi.fn(() => Promise.resolve()),
}));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));
vi.mock("~/settings/queries", () => ({
  setSettingValue: mocks.setSettingValue,
}));
vi.mock("~/shared/config", () => ({ useConfigValue: () => false }));
vi.mock("./portable-copy", () => ({ PortableCopySettings: () => null }));

import { AppSettingsView, AutomaticUpdatesSetting } from "./app-settings";

describe("app settings", () => {
  afterEach(cleanup);

  it("toggles automatic updates", () => {
    render(<AutomaticUpdatesSetting appStoreBuild={false} />);
    fireEvent.click(
      screen.getByRole("switch", { name: "Automatically install updates" }),
    );
    expect(mocks.setSettingValue).toHaveBeenCalledWith(
      "automatic_updates",
      true,
    );
  });

  it("hides direct-distribution controls in App Store builds", () => {
    render(
      <>
        <AppSettingsView appStoreBuild />
        <AutomaticUpdatesSetting appStoreBuild />
      </>,
    );
    expect(
      screen.queryByRole("switch", { name: "Start Librelog at login" }),
    ).toBeNull();
    expect(
      screen.queryByRole("switch", { name: "Automatically install updates" }),
    ).toBeNull();
    expect(
      screen.getByRole("switch", { name: "Show app in Dock" }),
    ).toBeTruthy();
  });
});
