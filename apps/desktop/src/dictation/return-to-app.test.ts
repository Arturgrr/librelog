import { describe, expect, it } from "vitest";

import { returnTarget } from "./return-to-app";

describe("returnTarget", () => {
  it("returns only to an app another one replaced while recording, not after", () => {
    const notes = { pid: 7, window: null };
    const popup = { pid: 9, window: "12" };
    expect(returnTarget(notes, popup)).toBe(notes);
    expect(returnTarget(notes, { pid: 7, window: "3" })).toBeNull();
    expect(returnTarget(notes, null)).toBeNull();
    expect(returnTarget(null, popup)).toBeNull();
  });
});
