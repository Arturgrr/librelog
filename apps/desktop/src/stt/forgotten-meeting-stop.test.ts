import { describe, expect, test } from "vitest";

import {
  createForgottenMeetingWatch,
  FORGOTTEN_MEETING_COUNTDOWN_SECONDS,
} from "./forgotten-meeting-stop";

const quiet = { mic: 0.05, speaker: 0 };
const speech = { mic: 0.6, speaker: 0 };

function setup(limits = { silenceMinutes: 10, maxHours: 0 }) {
  let now = 0;
  const watch = createForgottenMeetingWatch(() => now);
  const tick = (amplitude = quiet, status = "active") =>
    watch.tick({ status, sessionId: "s1", seconds: 0, amplitude }, limits);
  const run = (seconds: number, amplitude = quiet) => {
    let last = null;
    for (let i = 0; i < seconds; i += 1) {
      now += 1000;
      last = tick(amplitude) ?? last;
    }
    return last;
  };
  return { watch, tick, run };
}

describe("createForgottenMeetingWatch", () => {
  test("stops a silent recording only after the countdown runs out", () => {
    const { tick, run } = setup();
    tick();

    expect(run(10 * 60 - 1)).toBeNull();
    expect(run(1)).toMatchObject({ type: "countdown", first: true });
    expect(run(FORGOTTEN_MEETING_COUNTDOWN_SECONDS - 1)).toMatchObject({
      type: "countdown",
      secondsLeft: 1,
    });
    expect(run(1)).toEqual({
      type: "stop",
      sessionId: "s1",
      reason: { type: "silence", minutes: 10 },
    });
  });

  test("lasting sound or Keep recording ends the countdown, and a click does not", () => {
    const { watch, tick, run } = setup();
    tick();
    run(10 * 60);

    expect(run(1, speech)).toMatchObject({ type: "countdown" });
    expect(run(2, speech)).toEqual({ type: "resumed", sessionId: "s1" });

    // Silence starts over, then Keep recording sends it back to the start.
    expect(run(10 * 60 - 3)).toBeNull();
    expect(run(3)).toMatchObject({ type: "countdown", first: true });
    expect(watch.keepRecording("s1")).toBe(true);
    expect(run(10 * 60 - 1)).toBeNull();
  });

  test("time spent paused counts toward neither silence nor the duration limit", () => {
    let now = 0;
    const watch = createForgottenMeetingWatch(() => now);
    const limits = { silenceMinutes: 10, maxHours: 1 };
    const tick = (seconds: number, paused: boolean) =>
      watch.tick(
        {
          status: "active",
          sessionId: "s1",
          seconds,
          paused,
          amplitude: quiet,
        },
        limits,
      );
    tick(0, false);
    now += 9 * 60_000;
    expect(tick(9 * 60, false)).toBeNull();

    now += 2 * 3_600_000;
    expect(tick(9 * 60, true)).toBeNull();
    now += 1000;
    expect(tick(9 * 60, false)).toBeNull();
    now += 9 * 60_000;
    expect(tick(18 * 60, false)).toBeNull();
  });

  test("a duration limit counts down once and doesn't return after Keep recording", () => {
    const { watch, tick, run } = setup({ silenceMinutes: 0, maxHours: 1 });
    tick(speech);

    expect(run(3_600, speech)).toMatchObject({
      type: "countdown",
      reason: { type: "duration", hours: 1 },
    });
    watch.keepRecording("s1");
    expect(run(3_600, speech)).toBeNull();
  });

  test("a countdown whose limit is turned off to Never ends instead of stopping", () => {
    const limits = { silenceMinutes: 10, maxHours: 0 };
    const { tick, run } = setup(limits);
    tick();
    expect(run(10 * 60)).toMatchObject({ type: "countdown", first: true });

    limits.silenceMinutes = 0;
    expect(run(1)).toEqual({ type: "resumed", sessionId: "s1" });
    expect(run(FORGOTTEN_MEETING_COUNTDOWN_SECONDS)).toBeNull();
  });
});
