import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  previewImportFiles: vi.fn(),
  previewImportService: vi.fn(),
  readAppDictations: vi.fn(),
  readAppVocabulary: vi.fn(),
  readTextReplacements: vi.fn(),
  previewDictationImport: vi.fn(),
  importDictations: vi.fn(),
  updateSettingValues: vi.fn(),
  stored: vi.fn(),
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
vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));
vi.mock("~/dictation/history/store", () => mocks);
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) =>
    key === "personalization_dictionary_replacements"
      ? [{ from: "omw", to: "On my way" }]
      : JSON.stringify([{ term: "Turned Off" }]),
  useDictionaryEntries: () => [{ term: "Librelog", soundsLike: ["libre log"] }],
  resolveConfigValue: (key: string) =>
    key === "personalization_dictionary_replacements"
      ? mocks.stored().replacements
      : JSON.stringify([{ term: "Turned Off" }]),
  resolveDictionaryEntries: () => mocks.stored().entries,
}));
vi.mock("~/settings/queries", () => mocks);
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

let saved: Record<string, string> = {};

describe("ImportAppsSettings", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.getSecret.mockResolvedValue(ok(null));
    mocks.setSecret.mockResolvedValue(ok(null));
    mocks.stored.mockReturnValue({
      entries: [{ term: "Librelog", soundsLike: ["libre log"] }],
      replacements: [{ from: "omw", to: "On my way" }],
    });
    saved = {};
    mocks.updateSettingValues.mockImplementation(async (update) => {
      saved = update({});
    });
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

  it("shows how many dictations a CSV file adds before adding them", async () => {
    mocks.previewDictationImport.mockImplementation(async (found) => ({
      found: found.length,
      fresh: found.slice(0, 1),
      alreadyHere: 0,
      tooOld: 1,
      excluded: 0,
      overLimit: 0,
      blocked: null,
    }));
    mocks.importDictations.mockResolvedValue(1);
    renderRows();
    const csv = [
      "Original Transcript,Enhanced Transcript,Enhancement Model,Timestamp",
      '"hi, ana","Hi, Ana.",m,2026-05-01T10:00:00Z',
      "only heard,,,2026-04-01T10:00:00Z",
      "no date,,,",
    ].join("\n");
    fireEvent.change(await screen.findByTestId("dictations-csv-input"), {
      target: {
        files: [
          // jsdom's File can't be read.
          Object.assign(new File([csv], "history.csv"), {
            arrayBuffer: async () => new TextEncoder().encode(csv).buffer,
          }),
        ],
      },
    });
    const confirm = await screen.findByRole("button", { name: "Import 1" });
    expect(mocks.importDictations).not.toHaveBeenCalled();
    fireEvent.click(confirm);
    await screen.findByRole("status");
    const [found, source] = mocks.importDictations.mock.calls[0] ?? [];
    expect(source).toBe("VoiceInk");
    expect(found).toMatchObject([
      {
        // As crates/meeting-import names it when read from VoiceInk's store.
        id: "csv-d5ca22a6b7f037d30486bbb5dc3a7f0c",
        createdAt: Date.UTC(2026, 4, 1, 10),
        rawText: "hi, ana",
        finalText: "Hi, Ana.",
      },
      { rawText: "only heard", finalText: "only heard" },
    ]);
  });

  it("adds macOS text replacements without changing the Dictionary's own", async () => {
    mocks.readTextReplacements.mockResolvedValue(
      ok([
        { shortcut: "OMW", phrase: "On my way!" },
        { shortcut: "addr", phrase: "1 Main St" },
      ]),
    );
    renderRows();
    await screen.findByText("Text replacements from macOS");
    // The last row's.
    fireEvent.click(
      screen.getAllByRole("button", { name: "Import…" }).slice(-1)[0]!,
    );
    fireEvent.click(await screen.findByRole("button", { name: "Import 1" }));
    await screen.findByRole("status");
    expect(JSON.parse(saved.personalization_dictionary_replacements!)).toEqual([
      { from: "omw", to: "On my way" },
      { from: "addr", to: "1 Main St" },
    ]);
  });

  it("shows another app's new words and leaves the Dictionary's own entries as they are", async () => {
    mocks.readAppVocabulary.mockResolvedValue(
      ok({
        terms: ["librelog", "turned off", "Kubernetes", "kubernetes"],
        replacements: [
          { shortcut: "OMW", phrase: "On my way!" },
          { shortcut: "addr", phrase: "1 Main St" },
          { shortcut: "Addr", phrase: "2 Main St" },
        ],
      }),
    );
    renderRows();
    await screen.findByText("Words and replacements from other apps");
    fireEvent.keyDown(
      screen.getAllByRole("button", { name: "Import from…" })[1]!,
      { key: "Enter" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "VoiceInk" }));
    await screen.findByText("Kubernetes");
    screen.getByText("addr → 1 Main St");
    expect(mocks.updateSettingValues).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Import 2" }));
    await screen.findByRole("status");
    expect(mocks.readAppVocabulary).toHaveBeenCalledWith("voiceInk");
    expect(JSON.parse(saved.personalization_dictionary_terms!)).toEqual([
      "Librelog",
      "Kubernetes",
    ]);
    expect(JSON.parse(saved.personalization_dictionary_disabled!)).toEqual([
      { term: "Turned Off", soundsLike: [] },
    ]);
    expect(JSON.parse(saved.personalization_dictionary_replacements!)).toEqual([
      { from: "omw", to: "On my way" },
      { from: "addr", to: "1 Main St" },
    ]);
  });

  it("keeps what the Dictionary gained while the dialog was open", async () => {
    mocks.readTextReplacements.mockResolvedValue(
      ok([
        { shortcut: "addr", phrase: "1 Main St" },
        { shortcut: "brb", phrase: "Be right back" },
      ]),
    );
    renderRows();
    await screen.findByText("Text replacements from macOS");
    fireEvent.click(
      screen.getAllByRole("button", { name: "Import…" }).slice(-1)[0]!,
    );
    const confirm = await screen.findByRole("button", { name: "Import 2" });
    const meanwhile = [
      { from: "sig", to: "Best, Ana" },
      { from: "addr", to: "3 Main St" },
    ];
    mocks.stored.mockReturnValue({ entries: [], replacements: meanwhile });
    fireEvent.click(confirm);
    await screen.findByRole("status");
    expect(Object.keys(saved)).toEqual([
      "personalization_dictionary_replacements",
    ]);
    expect(JSON.parse(saved.personalization_dictionary_replacements!)).toEqual([
      ...meanwhile,
      { from: "brb", to: "Be right back" },
    ]);
  });
});
