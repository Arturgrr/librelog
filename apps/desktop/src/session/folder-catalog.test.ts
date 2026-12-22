import { createRequire } from "node:module";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  createFolder: vi.fn(),
  deleteFolder: vi.fn(),
  deleteFolderCatalog: vi.fn(),
  enqueueDatabaseWrite: vi.fn(
    async (_key: string, write: () => Promise<unknown>) => write(),
  ),
  ensureFolderCatalog: vi.fn(),
  execute: vi.fn(),
  loadTeams: vi.fn(async () => [] as { rootFolder: string }[]),
  moveSession: vi.fn(),
  renameFolder: vi.fn(),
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
    deleteFolder: mocks.deleteFolder,
    moveSession: mocks.moveSession,
    renameFolder: mocks.renameFolder,
  },
}));

vi.mock("~/db", () => ({
  liveQueryClient: { execute: mocks.execute },
  useLiveQuery: () => ({ data: [] }),
}));

vi.mock("~/spaces/queries", async (original) => ({
  ...(await original<object>()),
  loadTeams: mocks.loadTeams,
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
    mocks.deleteFolder.mockResolvedValue({ status: "ok", data: null });
    mocks.moveSession.mockResolvedValue({ status: "ok", data: null });
    mocks.renameFolder.mockResolvedValue({ status: "ok", data: null });
  });

  it("keeps a team's folder, and folders on their side of it", async () => {
    mocks.loadTeams.mockResolvedValue([{ rootFolder: "Work/Acme" }]);

    for (const [from, to] of [
      ["Home", "Work/Acme/Home"],
      ["Work/Acme/Sales", "Sales"],
      ["Work/Acme", "Work/Acme/Again"],
    ]) {
      await expect(renameNamedFolder(from!, to!)).rejects.toThrow(
        "note_belongs_to_another_space",
      );
    }
    for (const path of ["Work", "Work/Acme"]) {
      await expect(deleteNamedFolder(path)).rejects.toThrow(
        "team_folder_in_use",
      );
    }
    expect(mocks.renameFolder).not.toHaveBeenCalled();
    expect(mocks.moveSession).not.toHaveBeenCalled();

    await renameNamedFolder("Work/Acme", "Acme Inc");
    await renameNamedFolder("Work/Acme/Sales", "Work/Acme/Growth");
    expect(mocks.renameFolderCatalog).toHaveBeenCalledTimes(2);
    mocks.loadTeams.mockResolvedValue([]);
  });

  it("creates a named folder", async () => {
    await expect(createNamedFolder("CS 101")).resolves.toBe("CS 101");
  });

  it("rejects the unfiled folder", async () => {
    await expect(ensureFolderCatalog("")).rejects.toThrow(
      "invalid folder path",
    );
    expect(mocks.ensureFolderCatalog).not.toHaveBeenCalled();
  });

  it("refuses to rename onto an existing folder", async () => {
    mocks.execute.mockResolvedValue([{ present: 1 }]);

    await expect(renameNamedFolder("CS 101", "work")).rejects.toThrow(
      "folder_target_exists",
    );
    expect(mocks.renameFolder).not.toHaveBeenCalled();
    expect(mocks.renameFolderCatalog).not.toHaveBeenCalled();
  });

  it("renames a folder", async () => {
    await expect(renameNamedFolder("CS 101", "Algorithms")).resolves.toBe(
      "Algorithms",
    );
  });

  it("does not delete a folder if moving a note fails", async () => {
    mocks.execute.mockResolvedValue([
      { id: "session-1", folder_path: "CS 101" },
    ]);
    mocks.moveSession.mockResolvedValue({
      status: "error",
      error: "permission denied",
    });

    await expect(deleteNamedFolder("CS 101")).rejects.toThrow(
      "permission denied",
    );
    expect(mocks.deleteFolderCatalog).not.toHaveBeenCalled();
    expect(mocks.deleteFolder).not.toHaveBeenCalled();
  });

  it("moves only notes literally inside the deleted folder, not look-alike or other-case folders", async () => {
    const { DatabaseSync } = createRequire(import.meta.url)(
      "node:sqlite",
    ) as typeof import("node:sqlite");
    const database = new DatabaseSync(":memory:");
    database.exec(`
      CREATE TABLE sessions (id TEXT PRIMARY KEY, folder_path TEXT, deleted_at TEXT);
      INSERT INTO sessions (id, folder_path) VALUES
        ('own', 'Q1_2026'), ('inside', 'Q1_2026/Notes'), ('backslash', 'Q1_2026\\Notes'),
        ('look-alike', 'Q1-2026/Notes'), ('percent', 'Q1%2026/Notes'), ('other-case', 'q1_2026');
    `);
    mocks.execute.mockImplementation(async (sql: string, params: never[]) =>
      database.prepare(sql).all(...params),
    );

    await deleteNamedFolder("Q1_2026");

    expect(mocks.moveSession.mock.calls.map(([id]) => id).sort()).toEqual([
      "backslash",
      "inside",
      "own",
    ]);
  });

  it("does not update the catalog if creating a missing rename target fails", async () => {
    mocks.renameFolder.mockResolvedValue({
      status: "error",
      error: "Path error: folder_source_missing",
    });
    mocks.createFolder.mockResolvedValue({
      status: "error",
      error: "permission denied",
    });

    await expect(renameNamedFolder("Empty", "Named")).rejects.toThrow(
      "permission denied",
    );
    expect(mocks.renameFolderCatalog).not.toHaveBeenCalled();
  });

  it("propagates filesystem rename errors without updating the catalog", async () => {
    mocks.renameFolder.mockResolvedValue({
      status: "error",
      error: "permission denied",
    });

    await expect(renameNamedFolder("Existing", "New")).rejects.toThrow(
      "permission denied",
    );
    expect(mocks.renameFolderCatalog).not.toHaveBeenCalled();
  });

  it("maps a missing workspace to an empty id", async () => {
    await expect(loadFolderWorkspaceId("CS 101")).resolves.toBe("");
  });
});
