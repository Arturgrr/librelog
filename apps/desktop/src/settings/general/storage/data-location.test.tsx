import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  vaultBase: vi.fn(),
  execute: vi.fn(),
  openPath: vi.fn(),
}));

vi.mock("@tauri-apps/api/path", () => ({
  homeDir: async () => "/Users/test",
  dirname: async (path: string) => path.slice(0, path.lastIndexOf("/")),
}));
vi.mock("@anlg/plugin-settings", () => ({
  commands: { vaultBase: mocks.vaultBase },
}));
vi.mock("@anlg/plugin-opener2", () => ({
  commands: { openPath: mocks.openPath },
}));
vi.mock("~/db", () => ({ liveQueryClient: { execute: mocks.execute } }));

import { DataLocationRow } from "./data-location";

const stableDir = "/Users/test/Library/Application Support/librelog";
const nightlyDir =
  "/Users/test/Library/Application Support/com.arturgrr.librelog.nightly";

function renderRow() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <DataLocationRow />
    </QueryClientProvider>,
  );
}

describe("DataLocationRow", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.vaultBase.mockResolvedValue({ status: "ok", data: stableDir });
    mocks.execute.mockResolvedValue([
      { seq: 0, name: "main", file: `${stableDir}/app.db` },
    ]);
    mocks.openPath.mockResolvedValue({ status: "ok", data: null });
  });
  afterEach(cleanup);

  it("opens the data folder, which also holds the database", async () => {
    renderRow();
    await screen.findByText("~/Library/Application Support/librelog");
    expect(screen.getAllByRole("button", { name: "Open folder" })).toHaveLength(
      1,
    );
    fireEvent.click(screen.getByRole("button", { name: "Open folder" }));
    expect(mocks.openPath).toHaveBeenCalledWith(stableDir, null);
  });

  it("lists the shared notes database separately when Nightly keeps its own data folder", async () => {
    mocks.vaultBase.mockResolvedValue({ status: "ok", data: nightlyDir });
    renderRow();
    await screen.findByText("~/Library/Application Support/librelog");

    const buttons = screen.getAllByRole("button", { name: "Open folder" });
    fireEvent.click(buttons[1]);
    expect(mocks.openPath).toHaveBeenCalledWith(stableDir, null);
  });
});
