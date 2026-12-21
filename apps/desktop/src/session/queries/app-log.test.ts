import { describe, expect, it } from "vitest";

import { summarizeAppLog } from "./app-log";

const row = (app_name: string, from: number, to: number) => ({
  app_name,
  app_id: "",
  window_title: "",
  started_at: new Date(from).toISOString(),
  ended_at: new Date(to).toISOString(),
});

describe("summarizeAppLog", () => {
  it("adds up each app's stretches, longest first", () => {
    expect(
      summarizeAppLog([
        row("Zoom", 0, 60_000),
        row("Notes", 60_000, 90_000),
        row("Zoom", 90_000, 120_000),
      ]),
    ).toEqual([
      { app_name: "Zoom", ms: 90_000 },
      { app_name: "Notes", ms: 30_000 },
    ]);
  });
});
