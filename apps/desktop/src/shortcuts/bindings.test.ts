import { expect, it, vi } from "vitest";

vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));

import { readShortcut, shortcutConflicts, writeShortcut } from "./bindings";
import { shortcutDefinition, SHORTCUTS } from "./registry";

const meeting = shortcutDefinition("meeting_shortcut");
const dictation = shortcutDefinition("dictation_shortcuts");

it("keeps the keys of a shortcut that is off, and its alternatives", () => {
  const bindings = [{ shortcut: "Alt+KeyM" }, { shortcut: "Alt+KeyN" }];
  const on = writeShortcut(meeting, { on: true, bindings }, {});
  expect(on.meeting_shortcut).toBe("Alt+KeyM");
  expect(readShortcut(meeting, on)).toEqual({ on: true, bindings });

  const off = writeShortcut(meeting, { on: false, bindings }, on);
  expect(off.meeting_shortcut).toBe("");
  expect(readShortcut(meeting, off)).toEqual({ on: false, bindings });
});

it("turns dictation shortcuts off and on again with their modes", () => {
  const bindings = [
    { shortcut: "Fn", mode: "hold" as const },
    { shortcut: "Control+Alt+Space", mode: "tap" as const },
  ];
  const read = (saved: ReturnType<typeof writeShortcut>) =>
    readShortcut(dictation, {
      ...saved,
      dictation_shortcuts: JSON.parse(saved.dictation_shortcuts as string),
      dictation_shortcut_modes: JSON.parse(
        saved.dictation_shortcut_modes as string,
      ),
    });
  expect(read(writeShortcut(dictation, { on: false, bindings }, {}))).toEqual({
    on: false,
    bindings,
  });
  expect(read(writeShortcut(dictation, { on: true, bindings }, {}))).toEqual({
    on: true,
    bindings,
  });
});

it("finds keys two shortcuts share, but not those of a feature turned off", () => {
  const states = new Map(
    SHORTCUTS.map(({ key }) => [
      key,
      {
        on: key === "meeting_shortcut" || key === "capture_shortcut_area",
        bindings: [{ shortcut: "Alt+Shift+Digit4" }],
      },
    ]),
  );
  expect(shortcutConflicts(states, () => true).get("meeting_shortcut")).toEqual(
    { shortcut: "Alt+Shift+Digit4", other: "capture_shortcut_area" },
  );
  expect(shortcutConflicts(states, () => false).size).toBe(0);
});
