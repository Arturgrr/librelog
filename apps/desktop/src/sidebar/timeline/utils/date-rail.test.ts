import { describe, expect, it } from "vitest";

import { buildDateRail, dayAfterSpan, dayAtFraction } from "./date-rail";

const entry = (id: string, iso: string) => ({
  id,
  title: `Title ${id}`,
  time: new Date(iso),
});

const newestFirst = [
  entry("a", "2026-12-20T15:00:00Z"),
  entry("b", "2026-12-20T09:00:00Z"),
  entry("c", "2026-12-12T09:00:00Z"),
  entry("d", "2026-11-28T09:00:00Z"),
  entry("e", "2026-11-03T09:00:00Z"),
  entry("f", "2026-10-01T09:00:00Z"),
];

describe("date rail", () => {
  it("groups notes by day and month in list order", () => {
    const rail = buildDateRail(newestFirst, "UTC");
    expect(rail.days.map((day) => [day.key, day.start, day.titles])).toEqual([
      ["2026-12-20", 0, ["Title a", "Title b"]],
      ["2026-12-12", 2, ["Title c"]],
      ["2026-11-28", 3, ["Title d"]],
      ["2026-11-03", 4, ["Title e"]],
      ["2026-10-01", 5, ["Title f"]],
    ]);
    expect(
      rail.months.map((month) => [month.key, month.start, month.count]),
    ).toEqual([
      ["2026-12", 0, 3],
      ["2026-11", 3, 2],
      ["2026-10", 5, 1],
    ]);
  });

  it("uses the chosen time zone for the day", () => {
    const rail = buildDateRail(
      [entry("late", "2026-12-20T02:00:00Z")],
      "America/Sao_Paulo",
    );
    expect(rail.days[0].key).toBe("2026-12-19");
  });

  it("maps a spot on the rail to the day there", () => {
    const rail = buildDateRail(newestFirst, "UTC");
    expect(dayAtFraction(rail, 0)).toBe(0);
    expect(dayAtFraction(rail, 0.2)).toBe(0);
    expect(dayAtFraction(rail, 0.4)).toBe(1);
    expect(dayAtFraction(rail, 0.99)).toBe(4);
    expect(dayAtFraction(rail, 1.5)).toBe(4);
    expect(dayAtFraction(buildDateRail([]), 0.5)).toBe(-1);
  });

  it("steps by day, week or month", () => {
    const rail = buildDateRail(newestFirst, "UTC");
    expect(dayAfterSpan(rail, 0, 1, "day")).toBe(1);
    expect(dayAfterSpan(rail, 0, -1, "day")).toBe(0);
    expect(dayAfterSpan(rail, 0, 1, "week")).toBe(1);
    expect(dayAfterSpan(rail, 1, 1, "week")).toBe(2);
    expect(dayAfterSpan(rail, 0, 1, "month")).toBe(3);
    expect(dayAfterSpan(rail, 4, -1, "month")).toBe(3);
    expect(dayAfterSpan(rail, 3, 2, "month")).toBe(4);
  });
});
