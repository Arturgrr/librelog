import { beforeEach, describe, expect, it, vi } from "vitest";

import type { Team } from "./queries";

const mocks = vi.hoisted(() => ({
  // The company a note belongs to, or null for a personal one.
  home: null as string | null,
  held: false,
  giveNote: vi.fn(async () => ({ status: "ok", data: null })),
  takeBackNote: vi.fn(async () => ({ status: "ok", data: true })),
  downloadFile: vi.fn(async (_id: string, file: string) => ({
    status: "ok",
    data: `/tmp/${file}`,
  })),
  audioImport: vi.fn(async () => ({ status: "ok", data: null })),
  attachmentImport: vi.fn(async () => ({ status: "ok", data: null })),
  audioExist: vi.fn(async () => ({ status: "ok", data: true })),
}));

vi.mock("@anlg/plugin-server", () => ({
  commands: {
    giveNote: mocks.giveNote,
    takeBackNote: mocks.takeBackNote,
    copyNote: async () => ({ status: "ok", data: "copy" }),
    downloadFile: mocks.downloadFile,
  },
}));
vi.mock("@anlg/plugin-fs-sync", () => ({
  commands: {
    audioExist: mocks.audioExist,
    audioPath: async () => ({ status: "ok", data: "/n1/audio.mp3" }),
    audioImport: mocks.audioImport,
    attachmentImport: mocks.attachmentImport,
    attachmentList: async () => ({
      status: "ok",
      data: [{ path: "C:\\notes\\n1\\plan.pdf" }],
    }),
  },
}));
vi.mock("~/settings/servers/upload", () => ({
  WRITES: ["owner", "admin", "editor"],
}));
vi.mock("~/settings/servers/api", () => ({
  unwrap: async (
    result: Promise<{ status: string; data: unknown; error?: string }>,
  ) => {
    const { status, data, error } = await result;
    if (status === "error") throw new Error(error);
    return data;
  },
  serverRequest: async () => [
    { id: "f1", kind: "audio", name: "audio.mp3", status: "ready" },
    { id: "f2", kind: "attachment", name: "plan.pdf", status: "ready" },
    { id: "f3", kind: "attachment", name: "budget.xlsx", status: "ready" },
    { id: "f4", kind: "attachment", name: "half.png", status: "uploading" },
  ],
}));
vi.mock("./queries", async (original) => {
  const queries = await original<typeof import("./queries")>();
  const team = (spaceId: string, rootFolder: string) =>
    ({
      spaceId,
      rootFolder,
      connectionId: "c1",
      name: rootFolder,
      role: "editor",
    }) as Team;
  const teams = [team("acme", "Acme"), team("beta", "Beta")];
  return {
    ...queries,
    loadTeams: async () => teams,
    loadNoteSpace: async () => ({
      spaceId: mocks.home,
      team: teams.find(({ spaceId }) => spaceId === mocks.home) ?? null,
      held: mocks.held,
    }),
  };
});

import {
  backToPersonal,
  copyToPersonal,
  crossesSpaces,
  downloadMissingFiles,
  moveToTeam,
  useSpaceDialog,
} from "./moving";

const acme = {
  spaceId: "acme",
  rootFolder: "Acme",
  connectionId: "c1",
} as Team;

beforeEach(() => {
  vi.clearAllMocks();
  mocks.home = null;
  useSpaceDialog.getState().close();
});

describe("filing a note in a folder", () => {
  it("asks before a personal note goes to a company", async () => {
    expect(await crossesSpaces("n1", "Acme/Sales")).toBe(true);
    expect(useSpaceDialog.getState().dialog).toMatchObject({
      kind: "move",
      folder: "Acme/Sales",
      team: { spaceId: "acme" },
    });
    expect(mocks.giveNote).not.toHaveBeenCalled();
  });

  it("leaves a personal note alone in personal folders", async () => {
    expect(await crossesSpaces("n1", "Acme 2")).toBe(false);
    expect(await crossesSpaces("n1", "")).toBe(false);
    expect(useSpaceDialog.getState().dialog).toBeNull();
  });

  it("files a company's note inside its own folders", async () => {
    mocks.home = "acme";
    expect(await crossesSpaces("n1", "Acme/Sales")).toBe(false);
  });

  it.each(["Beta", "Clients"])(
    "offers a copy when a company's note would go to %s",
    async (folder) => {
      mocks.home = "acme";
      expect(await crossesSpaces("n1", folder)).toBe(true);
      expect(useSpaceDialog.getState().dialog).toMatchObject({
        kind: "copy",
        team: { spaceId: "acme" },
      });
    },
  );
});

describe("changing whose a note is", () => {
  it("gives a note to the folder picked inside the company's", async () => {
    await moveToTeam("n1", acme, "Acme/Sales/2026");
    expect(mocks.giveNote).toHaveBeenLastCalledWith("n1", "acme", "Sales/2026");
    await moveToTeam("n1", acme, "Clients");
    expect(mocks.giveNote).toHaveBeenLastCalledWith("n1", "acme", "");
  });

  it("says so when the company already has the note", async () => {
    mocks.takeBackNote.mockResolvedValueOnce({ status: "ok", data: false });
    await expect(backToPersonal("n1")).rejects.toThrow("already sent");
  });

  it("copies the note with its files", async () => {
    expect(await copyToPersonal("n1")).toEqual({
      id: "copy",
      filesFailed: false,
    });
    expect(mocks.audioImport).toHaveBeenCalledWith("copy", "/n1/audio.mp3");
    expect(mocks.attachmentImport).toHaveBeenCalledWith(
      "copy",
      "C:\\notes\\n1\\plan.pdf",
      "plan.pdf",
    );
  });

  it("keeps the copy when a file fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    mocks.audioImport.mockRejectedValueOnce(new Error("disk"));
    expect(await copyToPersonal("n1")).toEqual({
      id: "copy",
      filesFailed: true,
    });
  });
});

it("downloads only the finished files that are not here", async () => {
  mocks.audioExist.mockResolvedValueOnce({ status: "ok", data: false });
  await downloadMissingFiles("n1", acme);
  expect(mocks.downloadFile.mock.calls).toEqual([
    ["c1", "f1"],
    ["c1", "f3"],
  ]);
  expect(mocks.audioImport).toHaveBeenCalledWith("n1", "/tmp/f1");
  expect(mocks.attachmentImport).toHaveBeenCalledWith(
    "n1",
    "/tmp/f3",
    "budget.xlsx",
  );
});
