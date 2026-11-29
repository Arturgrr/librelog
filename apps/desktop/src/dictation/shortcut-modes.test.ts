import { describe, expect, it, vi } from "vitest";

vi.mock("~/settings/queries", () => ({ setSettingValues: vi.fn() }));
vi.mock("~/shared/config", () => ({ useConfigValue: vi.fn() }));

import { dictationShortcutEntries } from "./shortcut-modes";

describe("dictation shortcut modes", () => {
  it("gives shortcuts saved before modes the mode the Hands-free switch meant", () => {
    const shortcuts = ["Control+Alt+Space", "Fn", "Alt+KeyD"];
    expect(
      dictationShortcutEntries(shortcuts, [], true).map((entry) => entry.mode),
    ).toEqual(["tap", "tap", "tap"]);
    expect(
      dictationShortcutEntries(shortcuts, ["doubleTap", "bogus"], false).map(
        (entry) => entry.mode,
      ),
    ).toEqual(["doubleTap", "holdOrDoubleTap", "holdOrDoubleTap"]);
  });
});
