import { describe, expect, it } from "vitest";

import { matchFolders } from "./suggested-folders";

describe("matchFolders", () => {
  const existing = ["Client", "Client/Aurora", "Project", "Project/Checkout"];

  it("keeps to the existing folders and skips the ones the note is in", () => {
    expect(
      matchFolders(["#project/checkout", "invented", "client", "a//b"], {
        existing,
        current: ["Client/Aurora"],
        allowNew: false,
      }),
    ).toEqual(["Project/Checkout"]);
  });

  it("takes new folders only when they are allowed, inside the ones there are", () => {
    expect(
      matchFolders(["project/Search"], {
        existing,
        current: [],
        allowNew: true,
      }),
    ).toEqual(["Project/Search"]);
  });
});
