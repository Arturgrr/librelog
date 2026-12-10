import { describe, expect, it } from "vitest";

import { matchesInAppShortcut, opensCommandPalette } from "./shortcut";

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

describe("opensCommandPalette", () => {
  it("lets a shortcut without Ctrl or Command type into a text field", () => {
    const input = document.createElement("input");
    document.body.append(input);
    const shiftA = { ...press("KeyA", { shiftKey: true }), repeat: false };

    expect(
      opensCommandPalette({ ...shiftA, target: input }, "Shift+KeyA"),
    ).toBe(false);
    expect(
      opensCommandPalette({ ...shiftA, target: document.body }, "Shift+KeyA"),
    ).toBe(true);
    expect(
      opensCommandPalette(
        {
          ...press("KeyK", { ctrlKey: true, shiftKey: true }),
          repeat: false,
          target: input,
        },
        "Control+Shift+KeyK",
      ),
    ).toBe(true);
    input.remove();
  });
});
