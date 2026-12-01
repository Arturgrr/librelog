import { describe, expect, test } from "vitest";

import { createSystemAudioSilenceWatch } from "./system-audio-silence";

function live(mic: number, speaker: number, health: boolean | null = true) {
  return {
    status: "active",
    sessionId: "s1",
    amplitude: { mic, speaker },
    captureHealth: { speaker: health },
  };
}

describe("createSystemAudioSilenceWatch", () => {
  test("warns once when only the microphone is heard for two minutes, and not through a call's pauses", () => {
    let now = 0;
    const silent = createSystemAudioSilenceWatch(() => now);
    const run = (seconds: number, snapshot: ReturnType<typeof live>) => {
      const warnings = [];
      for (let i = 0; i < seconds; i += 1) {
        now += 1000;
        if (silent(snapshot)) warnings.push(now);
      }
      return warnings.length;
    };
    silent(live(0.1, 0));

    // Quiet on both sides is no sign of a missing channel.
    expect(run(200, live(0.1, 0))).toBe(0);
    // The other side spoke now and then: no warning.
    expect(run(1, live(0.2, 0.5))).toBe(0);
    expect(run(100, live(0.6, 0))).toBe(0);
    expect(run(1, live(0.2, 0.5))).toBe(0);
    expect(run(100, live(0.6, 0))).toBe(0);

    expect(run(1, live(0.2, 0.5))).toBe(0);
    expect(run(130, live(0.6, 0))).toBe(1);
    expect(run(300, live(0.6, 0))).toBe(0);
  });

  test("leaves a system audio channel that failed to its own warning", () => {
    let now = 0;
    const silent = createSystemAudioSilenceWatch(() => now);
    let warned = false;
    for (let i = 0; i < 300; i += 1) {
      now += 1000;
      warned ||= silent(live(0.6, 0, false));
    }
    expect(warned).toBe(false);
  });
});
