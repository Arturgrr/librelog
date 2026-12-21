import { describe, expect, it } from "vitest";

import {
  hudAppearance,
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

describe("hudAppearance", () => {
  it("is null for the usual look and keeps values in range", () => {
    expect(
      hudAppearance({
        scale: 100,
        opacity: 100,
        color: "",
        reduceMotion: false,
      }),
    ).toBeNull();
    expect(
      hudAppearance({
        scale: 125,
        opacity: 5,
        color: "#FF8800",
        reduceMotion: false,
      }),
    ).toEqual({
      scale: 125,
      opacity: 30,
      color: 0xff8800,
      reduceMotion: false,
    });
    expect(
      hudAppearance({
        scale: 300,
        opacity: 100,
        color: "red",
        reduceMotion: true,
      }),
    ).toEqual({ scale: 100, opacity: 100, color: null, reduceMotion: true });
  });
});
