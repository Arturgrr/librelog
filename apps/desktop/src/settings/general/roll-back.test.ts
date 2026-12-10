import { describe, expect, it, vi } from "vitest";

vi.mock("~/db", () => ({ liveQueryClient: { execute: vi.fn() } }));

import { canOpenDatabase } from "./roll-back";

describe("canOpenDatabase", () => {
  it("allows going back only while no breaking migration is newer than the previous version", () => {
    const previous = { version: "0.16.0", schema: 20261130120500 };

    expect(canOpenDatabase(previous, 0)).toBe(true);
    expect(canOpenDatabase(previous, 20261001000000)).toBe(true);
    expect(canOpenDatabase(previous, 20261216000000)).toBe(false);
    expect(canOpenDatabase({ version: "0.16.0", schema: null }, 0)).toBe(true);
    expect(
      canOpenDatabase({ version: "0.16.0", schema: null }, 20261001000000),
    ).toBe(false);
  });
});
