import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  previewImportFiles: vi.fn(),
  previewImportService: vi.fn(),
  importPreviewed: vi.fn(),
  getSecret: vi.fn(),
  setSecret: vi.fn(),
  open: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage = () => {};
  },
}));
vi.mock("@tauri-apps/api/path", () => ({ downloadDir: async () => "/tmp" }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: mocks.open }));
vi.mock("@anlg/plugin-library", () => ({ commands: mocks }));
vi.mock("@anlg/plugin-store2", () => ({ commands: mocks }));
vi.mock("~/session/queries/folders", () => ({
  useFolderPaths: () => ["Work"],
}));

import { ImportAppsSettings } from "./import-apps";

const ok = (data: unknown) => ({ status: "ok", data });
const item = (index: number, title: string, earlier: string | null) => ({
  index,
  title,
  earlier,
  source: "otter",
  startedAt: 0,
  folder: "",
  transcript: true,
});

function renderRows() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <ImportAppsSettings />
    </QueryClientProvider>,
  );
}

describe("ImportAppsSettings", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.getSecret.mockResolvedValue(ok(null));
    mocks.setSecret.mockResolvedValue(ok(null));
  });
  afterEach(cleanup);

  it("imports only what is chosen and not here yet", async () => {
    mocks.open.mockResolvedValue(["/tmp/otter.zip"]);
    mocks.previewImportFiles.mockResolvedValue(
      ok({
        items: [
          item(0, "Weekly", null),
          item(1, "Old", "here"),
          item(2, "Private", null),
        ],
        failures: [{ what: "scan.pdf", reason: "This file is too large." }],
        skipped: 0,
      }),
    );
    mocks.importPreviewed.mockResolvedValue(
      ok({
        added: 1,
        alreadyHere: 0,
        inTrash: 0,
        failures: [],
        stopped: false,
      }),
    );
    renderRows();
    fireEvent.click(await screen.findByRole("button", { name: "Files…" }));
    await screen.findByText("scan.pdf: This file is too large.");
    fireEvent.click(screen.getByRole("checkbox", { name: /Private/ }));
    fireEvent.click(screen.getByRole("button", { name: "Import 1" }));
    await screen.findByText("Import finished");
    expect(mocks.importPreviewed.mock.calls[0]?.slice(0, 3)).toEqual([
      [0],
      null,
      null,
    ]);
  });

  it("keeps a service's key in the credential store", async () => {
    mocks.previewImportService.mockResolvedValue({
      status: "error",
      error: "Granola did not accept the API key.",
    });
    renderRows();
    const [granola] = await screen.findAllByPlaceholderText("API key");
    fireEvent.change(granola!, { target: { value: " grn_key " } });
    fireEvent.submit(granola!.closest("form")!);
    await screen.findByText("Granola did not accept the API key.");
    expect(mocks.setSecret).toHaveBeenCalledWith(
      "import-api-keys",
      "granola",
      "grn_key",
    );
  });
});
