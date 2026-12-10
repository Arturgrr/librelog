import { describe, expect, it } from "vitest";

import { matchesInAppShortcut } from "./shortcut";

const press = (
  code: string,
  modifiers: Partial<
    Record<"ctrlKey" | "altKey" | "shiftKey" | "metaKey", boolean>
  > = {},
) => ({
  code,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...modifiers,
});

describe("matchesInAppShortcut", () => {
  it("matches a recorded shortcut only with exactly its modifiers", () => {
    const shortcut = "Control+Shift+KeyK";

    expect(
      matchesInAppShortcut(
        press("KeyK", { ctrlKey: true, shiftKey: true }),
        shortcut,
      ),
    ).toBe(true);
    expect(
      matchesInAppShortcut(press("KeyK", { ctrlKey: true }), shortcut),
    ).toBe(false);
    expect(
      matchesInAppShortcut(
        press("KeyK", { ctrlKey: true, shiftKey: true, altKey: true }),
        shortcut,
      ),
    ).toBe(false);
    expect(matchesInAppShortcut(press("KeyK"), "")).toBe(false);
  });
});
