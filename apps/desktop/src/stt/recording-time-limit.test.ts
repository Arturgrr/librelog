import { describe, expect, test } from "vitest";

import {
  getSessionReachingTimeLimit,
  RECORDING_TIME_LIMIT_SECONDS,
} from "./recording-time-limit";

describe("getSessionReachingTimeLimit", () => {
  test("stops a recording once, when it reaches 12 hours", () => {
    const below = {
      status: "active",
      sessionId: "session-1",
      seconds: RECORDING_TIME_LIMIT_SECONDS - 1,
    };
    const atLimit = { ...below, seconds: RECORDING_TIME_LIMIT_SECONDS };
    const later = { ...below, seconds: RECORDING_TIME_LIMIT_SECONDS + 1 };

    expect(getSessionReachingTimeLimit(below, below)).toBeNull();
    expect(getSessionReachingTimeLimit(atLimit, below)).toBe("session-1");
    expect(getSessionReachingTimeLimit(later, atLimit)).toBeNull();
    // A window that reattaches to a recording already past the limit stops it.
    expect(
      getSessionReachingTimeLimit(later, {
        status: "inactive",
        sessionId: null,
        seconds: 0,
      }),
    ).toBe("session-1");
  });
});
