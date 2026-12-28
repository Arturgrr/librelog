import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  createFolder: vi.fn(),
  deleteFolderCatalog: vi.fn(),
  enqueueDatabaseWrite: vi.fn(
    async (_key: string, write: () => Promise<unknown>) => write(),
  ),
  ensureFolderCatalog: vi.fn(),
  execute: vi.fn(),
  renameFolderCatalog: vi.fn(),
  updateFolderIcon: vi.fn(),
  updateFolderInstructions: vi.fn(),
  updateFolderWorkspace: vi.fn(),
}));

vi.mock("@anlg/plugin-session", () => ({
  commands: {
    deleteFolderCatalog: mocks.deleteFolderCatalog,
    ensureFolderCatalog: mocks.ensureFolderCatalog,
    renameFolderCatalog: mocks.renameFolderCatalog,
    updateFolderIcon: mocks.updateFolderIcon,
    updateFolderInstructions: mocks.updateFolderInstructions,
    updateFolderWorkspace: mocks.updateFolderWorkspace,
  },
}));

vi.mock("@anlg/plugin-fs-sync", () => ({
  commands: {
    createFolder: mocks.createFolder,
  },
}));

vi.mock("~/db", () => ({
  liveQueryClient: { execute: mocks.execute },
  useLiveQuery: () => ({ data: [] }),
}));

vi.mock("~/db/write-queue", () => ({
  enqueueDatabaseWrite: mocks.enqueueDatabaseWrite,
}));

import {
  createNamedFolder,
  deleteNamedFolder,
  ensureFolderCatalog,
  loadFolderWorkspaceId,
  renameNamedFolder,
} from "./folder-catalog";

describe("folder catalog", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    for (const command of [
      mocks.deleteFolderCatalog,
      mocks.ensureFolderCatalog,
      mocks.renameFolderCatalog,
      mocks.updateFolderIcon,
      mocks.updateFolderInstructions,
      mocks.updateFolderWorkspace,
    ]) {
      command.mockResolvedValue({ status: "ok", data: null });
    }
    mocks.execute.mockResolvedValue([]);
    mocks.createFolder.mockResolvedValue({ status: "ok", data: null });
  });

  it("creates a named folder", async () => {
    await expect(createNamedFolder("CS 101")).resolves.toBe("CS 101");
  });

  it("uses the folder whose name only differs in case", async () => {
    mocks.execute.mockResolvedValue([{ folder_path: "Work" }]);
    await expect(createNamedFolder("work/Plans")).resolves.toBe("Work/Plans");
    expect(mocks.createFolder).toHaveBeenCalledWith("Work/Plans");
  });

  it("rejects the unfiled folder", async () => {
    await expect(ensureFolderCatalog("")).rejects.toThrow(
      "invalid folder path",
    );
    expect(mocks.ensureFolderCatalog).not.toHaveBeenCalled();
  });

  it("joins a folder with the one already there only when asked to", async () => {
    await expect(renameNamedFolder("CS 101", "Algorithms")).resolves.toBe(
      "Algorithms",
    );
    await renameNamedFolder("CS 101", "Algorithms", { merge: true });

    expect(
      mocks.renameFolderCatalog.mock.calls.map(([request]) => request.merge),
    ).toEqual([false, true]);
  });

  it("says why a folder could not be renamed or deleted", async () => {
    mocks.renameFolderCatalog.mockResolvedValue({
      status: "error",
      error: "folder_target_exists",
    });
    mocks.deleteFolderCatalog.mockResolvedValue({
      status: "error",
      error: "permission denied",
    });

    await expect(renameNamedFolder("CS 101", "work")).rejects.toThrow(
      "folder_target_exists",
    );
    await expect(deleteNamedFolder("CS 101")).rejects.toThrow(
      "permission denied",
    );
  });

  it("maps a missing workspace to an empty id", async () => {
    await expect(loadFolderWorkspaceId("CS 101")).resolves.toBe("");
  });
});
