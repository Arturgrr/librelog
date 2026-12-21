import { describe, expect, it } from "vitest";

import { APP_LOG_MIN_MS, createAppLogTracker } from "./app-window-log";

const zoom = { name: "Zoom", id: "us.zoom.xos" };
const notes = { name: "Notes", id: null };

describe("createAppLogTracker", () => {
  it("closes a stretch when another app comes to the front", () => {
    const tracker = createAppLogTracker();
    expect(tracker.sample(zoom, 0)).toEqual([]);
    expect(tracker.sample(zoom, 5_000)).toEqual([]);
    const [entry] = tracker.sample(notes, 10_000);
    expect(entry).toMatchObject({
      app_name: "Zoom",
      app_id: "us.zoom.xos",
      window_title: "",
      started_at: new Date(0).toISOString(),
      ended_at: new Date(10_000).toISOString(),
    });
    expect(tracker.flush(20_000)).toMatchObject([
      { app_name: "Notes", app_id: "" },
    ]);
    expect(tracker.flush(30_000)).toEqual([]);
  });

  it("leaves out quick glances", () => {
    const tracker = createAppLogTracker();
    tracker.sample(zoom, 0);
    expect(tracker.sample(notes, APP_LOG_MIN_MS - 1)).toEqual([]);
    expect(tracker.sample(null, APP_LOG_MIN_MS * 3)).toHaveLength(1);
    expect(tracker.flush(APP_LOG_MIN_MS * 4)).toEqual([]);
  });
});
