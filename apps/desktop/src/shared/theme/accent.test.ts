import { describe, expect, it } from "vitest";

import { applyAccentColor, normalizeAccentColor } from "./accent";

describe("accent color", () => {
  it("falls back to the default for unknown values", () => {
    expect(normalizeAccentColor("blue")).toBe("blue");
    expect(normalizeAccentColor("chartreuse")).toBe("default");
    expect(normalizeAccentColor(undefined)).toBe("default");
  });

  it("sets and clears the primary and ring tokens", () => {
    const root = document.createElement("div");
    applyAccentColor(root, "green", false);
    expect(root.style.getPropertyValue("--primary")).toBe("#16a34a");
    expect(root.style.getPropertyValue("--ring")).toBe("#16a34a");
    applyAccentColor(root, "green", true);
    expect(root.style.getPropertyValue("--primary")).toBe("#22c55e");
    applyAccentColor(root, "default", true);
    expect(root.style.getPropertyValue("--primary")).toBe("");
    expect(root.style.getPropertyValue("--primary-foreground")).toBe("");
  });
});
