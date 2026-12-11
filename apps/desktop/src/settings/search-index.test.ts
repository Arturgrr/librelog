import { describe, expect, it } from "vitest";

import { shortcutSettings } from "./search-index";

describe("shortcutSettings", () => {
  it("lists every shortcut row on a page the user can open", () => {
    const shortcuts = shortcutSettings(
      (message) => message.message ?? message.id,
      (tab) => (tab === "capture" ? undefined : tab),
    );
    const ids = shortcuts.map((shortcut) => shortcut.id);

    expect(ids).toContain("command-palette-shortcut");
    expect(ids).toContain("meeting-shortcut");
    expect(ids).toContain("cancel-shortcut");
    expect(ids).not.toContain("capture-area-shortcut");
    expect(ids).not.toContain("auto-summary");
  });
});
