import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  takePendingSettingsLink: vi.fn(),
  windowShow: vi.fn(),
  openNew: vi.fn(),
}));

vi.mock("@anlg/plugin-deeplink2", () => ({
  commands: { takePendingSettingsLink: mocks.takePendingSettingsLink },
}));
vi.mock("@anlg/plugin-windows", () => ({
  commands: { windowShow: mocks.windowShow },
}));
vi.mock("~/store/zustand/tabs", () => ({
  useTabs: { getState: () => ({ openNew: mocks.openNew }) },
}));

import { takeSettingsLink, useSettingTarget } from "./links";

describe("settings links", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useSettingTarget.setState({ target: null });
  });

  it("opens the linked page on its setting, and General for an unknown page", async () => {
    mocks.takePendingSettingsLink.mockResolvedValueOnce({
      status: "ok",
      data: { page: "dictation-history", setting: "keep-audio" },
    });
    await takeSettingsLink();
    expect(mocks.windowShow).toHaveBeenCalledWith({ type: "main" });
    expect(mocks.openNew).toHaveBeenLastCalledWith({
      type: "settings",
      state: { tab: "dictation", section: "history" },
    });
    expect(useSettingTarget.getState().target).toBe("keep-audio");

    mocks.takePendingSettingsLink.mockResolvedValueOnce({
      status: "ok",
      data: { page: "unknown", setting: null },
    });
    await takeSettingsLink();
    expect(mocks.openNew).toHaveBeenLastCalledWith({
      type: "settings",
      state: { tab: "app", section: null },
    });

    // A setting that moved is found where it is now.
    mocks.takePendingSettingsLink.mockResolvedValueOnce({
      status: "ok",
      data: { page: "meetings", setting: "wake-word" },
    });
    await takeSettingsLink();
    expect(mocks.openNew).toHaveBeenLastCalledWith({
      type: "settings",
      state: { tab: "dictation", section: "general" },
    });

    mocks.takePendingSettingsLink.mockResolvedValueOnce({
      status: "ok",
      data: { page: "notes", setting: "suggest-tags" },
    });
    await takeSettingsLink();
    expect(mocks.openNew).toHaveBeenLastCalledWith({
      type: "settings",
      state: { tab: "notes", section: "folders" },
    });
    expect(useSettingTarget.getState().target).toBe("suggest-folders");

    mocks.takePendingSettingsLink.mockResolvedValueOnce({
      status: "ok",
      data: null,
    });
    mocks.openNew.mockClear();
    await takeSettingsLink();
    expect(mocks.openNew).not.toHaveBeenCalled();
  });
});
