import { describe, expect, test } from "vitest";

import {
  createRecordingTimeLimit,
  RECORDING_TIME_LIMIT_CHECK_MS,
  RECORDING_TIME_LIMIT_SECONDS,
} from "./recording-time-limit";

const LIMIT_MS = RECORDING_TIME_LIMIT_SECONDS * 1000;

describe("createRecordingTimeLimit", () => {
  test("stops a recording at 12 hours of wall clock however few ticks counted", () => {
    let now = 0;
    const reached = createRecordingTimeLimit(() => now);
    const live = { status: "active", sessionId: "session-1", seconds: 0 };

    expect(reached(live)).toBeNull();
    // A hidden window's throttled ticks counted only an hour.
    now = LIMIT_MS;
    expect(reached({ ...live, seconds: 3_600 })).toEqual({
      sessionId: "session-1",
      first: true,
    });
  });

  test("leaves the time a recording was paused out of the limit", () => {
    let now = 0;
    const reached = createRecordingTimeLimit(() => now);
    const live = { status: "active", sessionId: "session-1", seconds: 0 };

    expect(reached(live)).toBeNull();
    now = LIMIT_MS / 2;
    expect(
      reached({ ...live, seconds: RECORDING_TIME_LIMIT_SECONDS / 2 }),
    ).toBeNull();
    now = LIMIT_MS;
    expect(
      reached({
        ...live,
        seconds: RECORDING_TIME_LIMIT_SECONDS / 2,
        paused: true,
      }),
    ).toBeNull();
    now += 60_000;
    expect(
      reached({ ...live, seconds: RECORDING_TIME_LIMIT_SECONDS / 2 + 60 }),
    ).toBeNull();
  });

  test("retries a stop that left the recording running, announcing it once", () => {
    let now = LIMIT_MS;
    const reached = createRecordingTimeLimit(() => now);
    const live = {
      status: "active",
      sessionId: "session-1",
      seconds: RECORDING_TIME_LIMIT_SECONDS,
    };

    expect(reached(live)).toEqual({ sessionId: "session-1", first: true });
    expect(reached(live)).toBeNull();
    now += RECORDING_TIME_LIMIT_CHECK_MS;
    expect(reached(live)).toEqual({ sessionId: "session-1", first: false });
    expect(reached({ ...live, status: "finalizing" })).toBeNull();
  });
});
