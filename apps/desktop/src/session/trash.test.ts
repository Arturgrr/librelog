import { describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  deleteSessionFiles: vi.fn(),
  isSessionDeleted: vi.fn(),
  purgeTrashedSession: vi.fn(),
}));

vi.mock("@anlg/plugin-session", () => ({
  commands: { purgeTrashedSession: mocks.purgeTrashedSession },
}));

vi.mock("~/session/queries", () => ({
  deleteSessionFiles: mocks.deleteSessionFiles,
  isSessionDeleted: mocks.isSessionDeleted,
}));

import { deleteTrashedSessionForever } from "./trash";

describe("deleteTrashedSessionForever", () => {
  it("keeps the files of a note restored after the Trash list loaded", async () => {
    mocks.isSessionDeleted.mockResolvedValue(false);

    await deleteTrashedSessionForever("session-1");

    expect(mocks.deleteSessionFiles).not.toHaveBeenCalled();
    expect(mocks.purgeTrashedSession).not.toHaveBeenCalled();
  });
});
