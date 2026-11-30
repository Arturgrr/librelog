import { describe, expect, it, vi } from "vitest";

vi.mock("@anlg/plugin-notification", () => ({ commands: {} }));
vi.mock("~/settings/queries", () => ({ getStoredSettingValues: vi.fn() }));

import { describeChanges, dictationChanges } from "./changes";

describe("dictation changes", () => {
  it("names removed, added and replaced words but not case or punctuation", () => {
    const changes = dictationChanges(
      "um so let's meet on tuesday at three",
      "So let's meet on Wednesday at 3, please.",
    );
    expect(changes).toEqual([
      { type: "removed", text: "um" },
      { type: "same", text: "So let's meet on" },
      { type: "removed", text: "tuesday" },
      { type: "added", text: "Wednesday" },
      { type: "same", text: "at" },
      { type: "removed", text: "three" },
      { type: "added", text: "3, please." },
    ]);
    expect(describeChanges(changes!)).toBe(
      "− “um” · “tuesday” → “Wednesday” · “three” → “3, please.”",
    );
    expect(describeChanges(dictationChanges("ok thanks", "OK, thanks.")!)).toBe(
      "",
    );
  });
});
