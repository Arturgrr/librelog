import { describe, expect, it } from "vitest";

import {
  hudPositionBesideAnnotate,
  normalizeHudPosition,
} from "./hud-position";

describe("normalizeHudPosition", () => {
  it("keeps the notch to macOS and repairs values the HUD would misread", () => {
    for (const position of ["top", "bottom", "hidden", "notch"])
      expect(normalizeHudPosition(position, "macos")).toBe(position);
    expect(normalizeHudPosition("notch", "windows")).toBe("top");
    expect(normalizeHudPosition("notch", "linux")).toBe("top");
    expect(normalizeHudPosition("hidden", "linux")).toBe("hidden");
    expect(normalizeHudPosition("", "macos")).toBe("top");
    expect(normalizeHudPosition("left", "windows")).toBe("top");
  });
});

describe("hudPositionBesideAnnotate", () => {
  it("moves a HUD at the top out of Annotate's capsule while it shows", () => {
    expect(hudPositionBesideAnnotate("top", true)).toBe("bottom");
    expect(hudPositionBesideAnnotate("notch", true)).toBe("bottom");
    expect(hudPositionBesideAnnotate("hidden", true)).toBe("hidden");
    expect(hudPositionBesideAnnotate("top", false)).toBe("top");
  });
});
