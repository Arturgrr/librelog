import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  createBackup: vi.fn(),
  previewBackup: vi.fn(),
  restoreBackup: vi.fn(),
  open: vi.fn(),
  save: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage = () => {};
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: mocks.open,
  save: mocks.save,
}));
vi.mock("@anlg/plugin-library", () => ({ commands: mocks }));
vi.mock("~/shared/config", () => ({ useConfigValue: () => "forever" }));
vi.mock("~/shared/relaunch", () => ({ scheduleAutomaticRelaunch: vi.fn() }));
vi.mock("./disk-usage", () => ({
  formatSize: (bytes: number) => `${bytes} B`,
}));

import { BackupRow } from "./backup-row";

const counts = {
  notes: 0,
  transcripts: 0,
  recordings: 0,
  attachments: 0,
  folders: 0,
  contacts: 0,
  tags: 0,
  tasks: 0,
  templates: 0,
  noteTypes: 0,
  chats: 0,
  dailyNotes: 0,
  dictations: 0,
  captures: 0,
  annotations: 0,
  settings: 0,
};
const backup = {
  createdAt: "2026-12-23T10:00:00Z",
  appVersion: "0.22.0",
  platform: "linux",
  counts: { ...counts, notes: 12 },
  leftOut: [{ what: "trashedNotes", count: 3 }],
  bytes: 5,
};
const ok = (data: unknown) => ({ status: "ok", data });

function renderRow() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <BackupRow />
    </QueryClientProvider>,
  );
}

describe("BackupRow", () => {
  beforeEach(() => {
    vi.resetAllMocks();
  });
  afterEach(cleanup);

  it("says what never goes into the file, and what this one left out", async () => {
    mocks.save.mockResolvedValue("/tmp/a.librelog-backup");
    mocks.createBackup.mockResolvedValue(ok(backup));
    renderRow();
    screen.getByText(/API keys and passwords are never in it/);
    fireEvent.click(screen.getByLabelText("Include audio"));
    fireEvent.click(screen.getByRole("button", { name: "Back up…" }));
    await screen.findByText(/Notes in the Trash: 3/);
    expect(mocks.createBackup.mock.calls[0]?.slice(0, 2)).toEqual([
      "/tmp/a.librelog-backup",
      { recordings: false, captures: true },
    ]);
  });

  it("shows what a restore would add, and restores only when asked", async () => {
    mocks.open.mockResolvedValue("/tmp/a.librelog-backup");
    mocks.previewBackup.mockResolvedValue(
      ok({
        backup,
        plan: {
          toAdd: { ...counts, notes: 2 },
          bytesToAdd: 5,
          deletedHere: 1,
          titles: ["Kickoff", ""],
        },
      }),
    );
    mocks.restoreBackup.mockResolvedValue(
      ok({
        added: { ...counts, notes: 1 },
        deletedHere: 1,
        failures: [{ what: "Kickoff", reason: "no space" }],
        stopped: false,
      }),
    );
    renderRow();
    fireEvent.click(
      screen.getByRole("button", { name: "Restore from a backup…" }),
    );
    await screen.findByText("Kickoff · Untitled");
    expect(mocks.restoreBackup).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Restore" }));
    await screen.findByText("Restore finished");
    screen.getByText("Kickoff: no space");
  });

  it("offers nothing to restore when all of it is here", async () => {
    mocks.open.mockResolvedValue("/tmp/a.librelog-backup");
    mocks.previewBackup.mockResolvedValue(
      ok({
        backup,
        plan: { toAdd: counts, bytesToAdd: 0, deletedHere: 0, titles: [] },
      }),
    );
    renderRow();
    fireEvent.click(
      screen.getByRole("button", { name: "Restore from a backup…" }),
    );
    await screen.findByText("Everything in this backup is already here.");
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Restore" })).toBeNull(),
    );
  });
});
