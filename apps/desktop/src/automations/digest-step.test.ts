import { expect, test, vi } from "vitest";

vi.mock("~/db", () => ({ liveQueryClient: { execute: vi.fn() } }));
vi.mock("~/settings/queries", () => ({}));
vi.mock("~/note-types/queries", () => ({}));
vi.mock("~/session/content-queries", () => ({}));
vi.mock("~/session/queries/creation", () => ({}));

import { digestStart } from "./digest-step";

test("a weekly digest reads the last seven days", () => {
  const now = new Date("2026-12-21T08:00:00Z");
  expect(digestStart("week", now)).toEqual(new Date("2026-12-14T08:00:00Z"));
  expect(digestStart("day", now)).toEqual(new Date("2026-12-20T08:00:00Z"));
});
