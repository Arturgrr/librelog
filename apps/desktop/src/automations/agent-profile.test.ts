import { describe, expect, test, vi } from "vitest";

vi.mock("~/db", () => ({ liveQueryClient: { execute: vi.fn() } }));
vi.mock("~/settings/queries", () => ({ setSettingValues: vi.fn() }));
vi.mock("~/session/content-queries", () => ({
  loadSessionContentSnapshot: vi.fn(),
}));

import { isAgentProfileStale } from "./agent-profile";

describe("the agent profile's automatic update", () => {
  const now = new Date("2026-12-21T10:00:00Z");

  test("writes a profile never written, or a week old", () => {
    expect(isAgentProfileStale("", now)).toBe(true);
    expect(isAgentProfileStale("garbage", now)).toBe(true);
    expect(isAgentProfileStale("2026-12-14T10:00:00Z", now)).toBe(true);
  });

  test("leaves a profile written this week", () => {
    expect(isAgentProfileStale("2026-12-15T10:00:00Z", now)).toBe(false);
  });
});
