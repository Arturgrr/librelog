import { describe, expect, it } from "vitest";

import { matchTags } from "./suggested-tags";

describe("matchTags", () => {
  const existing = ["project", "project/checkout", "client/aurora"];

  it("keeps to the existing tags and skips the ones the note has", () => {
    expect(
      matchTags(["#Project/Checkout", "invented", "client", "not valid!"], {
        existing: [...existing, "client"],
        current: ["client/aurora"],
        allowNew: false,
      }),
    ).toEqual(["project/checkout"]);
  });

  it("takes new tags only when they are allowed", () => {
    expect(
      matchTags(["project/search"], { existing, current: [], allowNew: true }),
    ).toEqual(["project/search"]);
  });
});
