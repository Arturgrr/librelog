import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "linux" }));
vi.mock("~/capture/system", () => ({
  captureAvailable: () => false,
  captureOnLinux: () => false,
}));

import { shortcutSettings } from "./search-index";

describe("shortcutSettings", () => {
  it("lists every shortcut row of what this computer has", () => {
    const shortcuts = shortcutSettings(
      (message) => message.message ?? message.id,
      (tab) => tab,
    );
    const ids = shortcuts.map((shortcut) => shortcut.id);

    expect(ids).toContain("command-palette-shortcut");
    expect(ids).toContain("meeting-shortcut");
    expect(ids).toContain("cancel-shortcut");
    expect(ids).not.toContain("capture-area-shortcut");
    expect(ids).not.toContain("auto-summary");
  });
});
