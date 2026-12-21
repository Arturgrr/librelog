import { describe, expect, test } from "vitest";

import { digestStart, isScheduleDue, latestScheduledTime } from "./schedule";

// Local times, as the schedule is read in the person's time zone.
const at = (iso: string) => new Date(iso);

describe("scheduled automations", () => {
  test("a daily schedule's latest time is today once it has passed", () => {
    const daily = { frequency: "daily", weekday: 0, time: "09:30" } as const;
    expect(latestScheduledTime(daily, at("2026-12-21T10:00:00"))).toEqual(
      at("2026-12-21T09:30:00"),
    );
    expect(latestScheduledTime(daily, at("2026-12-21T09:00:00"))).toEqual(
      at("2026-12-20T09:30:00"),
    );
  });

  test("a weekly schedule's latest time is on its weekday", () => {
    // 2026-12-18 is a Friday (5); 2026-12-21 is a Monday.
    const friday = { frequency: "weekly", weekday: 5, time: "17:00" } as const;
    expect(latestScheduledTime(friday, at("2026-12-21T08:00:00"))).toEqual(
      at("2026-12-18T17:00:00"),
    );
    expect(latestScheduledTime(friday, at("2026-12-25T17:00:00"))).toEqual(
      at("2026-12-25T17:00:00"),
    );
  });

  test("runs once per scheduled time, catching up only the same day", () => {
    const daily = { frequency: "daily", weekday: 0, time: "08:00" } as const;
    const now = at("2026-12-21T08:01:00");
    expect(isScheduleDue(daily, null, now)).toBe(true);
    expect(isScheduleDue(daily, "2026-12-20T08:00:30", now)).toBe(true);
    expect(
      isScheduleDue(daily, at("2026-12-21T08:00:30").toISOString(), now),
    ).toBe(false);
    expect(isScheduleDue(daily, null, at("2026-12-21T21:00:00"))).toBe(false);
  });

  test("a weekly digest reads the last seven days", () => {
    expect(digestStart("week", at("2026-12-21T08:00:00Z"))).toEqual(
      at("2026-12-14T08:00:00Z"),
    );
    expect(digestStart("day", at("2026-12-21T08:00:00Z"))).toEqual(
      at("2026-12-20T08:00:00Z"),
    );
  });
});
