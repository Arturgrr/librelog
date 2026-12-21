import { describe, expect, it } from "vitest";

import { formatClock, parseClock, trimRange } from "./trim-time";

describe("parseClock", () => {
  it("reads seconds, minutes and hours", () => {
    expect(parseClock("75")).toBe(75_000);
    expect(parseClock("1:05.5")).toBe(65_500);
    expect(parseClock(" 1:02:03 ")).toBe(3_723_000);
  });

  it("refuses anything else", () => {
    expect(parseClock("")).toBeNull();
    expect(parseClock("1:-2")).toBeNull();
    expect(parseClock("a:10")).toBeNull();
    expect(parseClock("1:2:3:4")).toBeNull();
  });
});

describe("formatClock", () => {
  it("round-trips through parseClock", () => {
    for (const ms of [0, 65_500, 3_723_400]) {
      expect(parseClock(formatClock(ms))).toBe(ms);
    }
    expect(formatClock(65_500)).toBe("1:05.5");
    expect(formatClock(3_723_400)).toBe("1:02:03.4");
  });
});

describe("trimRange", () => {
  it("keeps a range within the recording", () => {
    expect(trimRange("0:10", "9:99:00", 60_000)).toEqual({
      startMs: 10_000,
      endMs: 60_000,
    });
  });

  it("explains a range it cannot keep", () => {
    expect(trimRange("x", "1:00", 60_000)).toEqual({ error: "invalid" });
    expect(trimRange("0:30", "0:20", 60_000)).toEqual({ error: "empty" });
    expect(trimRange("0", "1:00", 60_000)).toEqual({ error: "whole" });
  });
});
