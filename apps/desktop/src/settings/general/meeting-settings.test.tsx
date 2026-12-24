import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  platform: "macos",
  setSettingValue: vi.fn(() => Promise.resolve()),
}));

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => mocks.platform }));
vi.mock("~/settings/queries", () => ({
  setSettingValue: mocks.setSettingValue,
}));
vi.mock("~/shared/config", () => ({ useConfigValue: () => false }));

import { MeetingChatSettings } from "./meeting-settings";

describe("MeetingChatSettings", () => {
  afterEach(() => {
    cleanup();
    mocks.platform = "macos";
  });

  it("hides the call's chat on Windows until UI Automation lands", () => {
    mocks.platform = "windows";
    render(<MeetingChatSettings />);
    expect(screen.queryByRole("switch")).toBeNull();
  });

  it("exposes meeting chat capture and disclosure on Linux", () => {
    mocks.platform = "linux";
    render(<MeetingChatSettings />);
    expect(
      screen.getByText("Post recording disclosure in meeting chat"),
    ).toBeTruthy();
    expect(screen.getByText("Capture meeting chat in Memos")).toBeTruthy();
    expect(
      screen.getByText(/supported meetings using Accessibility/),
    ).toBeTruthy();
  });

  it("updates the recording disclosure setting", () => {
    render(<MeetingChatSettings />);
    fireEvent.click(
      screen.getByRole("switch", {
        name: "Post recording disclosure in meeting chat",
      }),
    );
    expect(mocks.setSettingValue).toHaveBeenCalledWith(
      "consent_auto_send_chat",
      true,
    );
  });
});
