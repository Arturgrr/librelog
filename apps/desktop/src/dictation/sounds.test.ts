import { describe, expect, it } from "vitest";

import { donePlays, normalizeSoundSet, soundLevel } from "./sounds";

describe("dictation sounds", () => {
  it("plays the done sound only for an insertion that lands well after the stop sound was heard", () => {
    expect(donePlays(1_000, 1_500)).toBe(false);
    expect(donePlays(1_000, 3_000)).toBe(true);
    expect(donePlays(null, 10_000)).toBe(false);
  });

  it("repairs a stored set or volume the sound player would misread", () => {
    expect(normalizeSoundSet("wood")).toBe("wood");
    expect(normalizeSoundSet("thock")).toBe("librelog");
    expect(soundLevel(35)).toBe(0.35);
    expect(soundLevel(250)).toBe(1);
    expect(soundLevel(-5)).toBe(0);
    expect(soundLevel(Number.NaN)).toBe(1);
  });
});
