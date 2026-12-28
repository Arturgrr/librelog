import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  execute: vi.fn(),
  holdModel: vi.fn(),
  getPreferredLanguages: vi.fn(),
  getTemplateSource: vi.fn(),
  setAutomaticUpdatesEnabled: vi.fn(async () => undefined),
  executeTransaction: vi.fn(
    (_statements: Array<{ sql: string; params: unknown[] }>) =>
      Promise.resolve([1]),
  ),
}));

vi.mock("@tauri-apps/plugin-os", () => ({
  platform: () => "macos",
  arch: () => "aarch64",
}));

vi.mock("@anlg/plugin-detect", () => ({
  commands: {
    getPreferredLanguages: mocks.getPreferredLanguages,
  },
}));

vi.mock("@anlg/plugin-local-stt", () => ({
  commands: {
    startServer: async () => ({ status: "ok" }),
    startFeatureServer: async () => ({ status: "ok" }),
    stopServer: async () => ({ status: "ok" }),
    holdModel: mocks.holdModel,
  },
}));

vi.mock("@anlg/plugin-template", () => ({
  commands: {
    getTemplateSource: mocks.getTemplateSource,
  },
}));

vi.mock("@anlg/plugin-updater2", () => ({
  commands: {
    setAutomaticUpdatesEnabled: mocks.setAutomaticUpdatesEnabled,
  },
}));

vi.mock("~/db", () => ({
  executeTransaction: mocks.executeTransaction,
  liveQueryClient: { execute: mocks.execute },
  useLiveQuery: vi.fn(() => ({ data: undefined })),
}));

import normalizeCases from "./normalize.cases.gen.json";
import {
  getStoredSettingValues,
  initializeApplicationSettings,
  parseSettingRows,
  setDownloadedSttSelection,
  setSettingValues,
  syncLocalSttServer,
  updateSettingValue,
  updateSettingValues,
} from "./queries";
import { SETTING_DEFINITIONS, type SettingKey } from "./schema";

import { flushDatabaseWrites } from "~/db/write-queue";
import { resolveConfigValue } from "~/shared/config";
import { usePendingSttSelection } from "~/store/zustand/pending-stt-selection";

describe("SQLite settings", () => {
  beforeEach(async () => {
    await flushDatabaseWrites();
    vi.clearAllMocks();
    usePendingSttSelection.setState({ selection: null, queuedDownloads: [] });
    mocks.executeTransaction.mockResolvedValue([1]);
    mocks.execute.mockResolvedValue([]);
    mocks.getPreferredLanguages.mockResolvedValue({
      status: "error",
      error: "unavailable",
    });
    mocks.getTemplateSource.mockResolvedValue({
      status: "ok",
      data: "- Use Markdown.",
    });
  });

  it("prewarms separate dictation and Annotate models only when enabled", async () => {
    const dictation = "gguf-whisper-large-v3-turbo";
    const annotate = "gguf-parakeet-tdt-0.6b-v3";
    const rows = [
      { id: "dictation_stt_provider", value_json: '"gguf"' },
      { id: "dictation_stt_model", value_json: JSON.stringify(dictation) },
      { id: "annotate_stt_provider", value_json: '"gguf"' },
      { id: "annotate_stt_model", value_json: JSON.stringify(annotate) },
    ];
    mocks.execute.mockResolvedValue(rows);
    await syncLocalSttServer();
    expect(mocks.holdModel).not.toHaveBeenCalled();

    mocks.execute.mockResolvedValue([
      ...rows,
      { id: "local_model_prewarm", value_json: "true" },
    ]);
    await syncLocalSttServer();
    expect(mocks.holdModel).toHaveBeenCalledWith(dictation, 60_000);
    expect(mocks.holdModel).toHaveBeenCalledWith(annotate, 60_000);
  });

  it("persists download completion without overriding newer provider choices", async () => {
    const rows = new Map<string, string>();
    mocks.execute.mockImplementation(async () =>
      Array.from(rows, ([id, value_json]) => ({ id, value_json })),
    );
    let heldKey: string | undefined;
    let releaseWrite = () => {};
    let startedWrite = () => {};
    let writeGate = Promise.resolve();
    mocks.executeTransaction.mockImplementation(async (statements) => {
      if (statements.some((statement) => statement.params[0] === heldKey)) {
        startedWrite();
        await writeGate;
      }
      for (const statement of statements) {
        rows.set(String(statement.params[0]), String(statement.params[1]));
      }
      return [1];
    });
    const selection = {
      provider: "soniqo",
      model: "soniqo-parakeet-batch",
    } as const;
    usePendingSttSelection.setState({ selection });
    await setDownloadedSttSelection(selection);
    expect((await getStoredSettingValues()).values).toMatchObject({
      current_stt_provider: "soniqo",
      current_stt_model: "soniqo-parakeet-batch",
    });

    // Hold an earlier write so the newer choice can cancel queued completion.
    heldKey = "theme";
    writeGate = new Promise<void>((resolve) => {
      releaseWrite = resolve;
    });
    const started = new Promise<void>((resolve) => {
      startedWrite = resolve;
    });
    const blocker = setSettingValues({ theme: "dark" });
    await started;
    usePendingSttSelection.setState({ selection });
    const completion = setDownloadedSttSelection(selection);
    const providerOnly = setSettingValues({
      current_stt_provider: "custom",
      current_stt_model: "",
    });
    releaseWrite();
    await Promise.all([blocker, completion, providerOnly]);
    expect((await getStoredSettingValues()).values).toMatchObject({
      current_stt_provider: "custom",
      current_stt_model: "",
    });

    // A provider prompt also wins after completion has started persisting.
    heldKey = "current_stt_provider";
    writeGate = new Promise<void>((resolve) => {
      releaseWrite = resolve;
    });
    const persisting = new Promise<void>((resolve) => {
      startedWrite = resolve;
    });
    usePendingSttSelection.setState({ selection });
    const activeCompletion = setDownloadedSttSelection(selection);
    await persisting;
    const promptChoice = setSettingValues({
      current_stt_provider: "deepgram",
      current_stt_model: "",
    });
    releaseWrite();
    await Promise.all([activeCompletion, promptChoice]);
    await setDownloadedSttSelection(selection);
    expect((await getStoredSettingValues()).values).toMatchObject({
      current_stt_provider: "deepgram",
      current_stt_model: "",
    });
  });

  it.each([
    {
      key: "theme",
      value: "dark",
      table: "synced_preferences",
    },
    {
      key: "theme",
      value: "light",
      table: "synced_preferences",
    },
    {
      key: "use_24_hour_time",
      value: true,
      table: "synced_preferences",
    },
    {
      key: "use_24_hour_time",
      value: false,
      table: "synced_preferences",
    },
    {
      key: "export_directory",
      value: "/Volumes/Work/Exports",
      table: "app_settings",
    },
    {
      key: "microphone_device",
      value: "External Microphone",
      table: "app_settings",
    },
    {
      key: "consent_auto_send_chat",
      value: false,
      table: "app_settings",
    },
    {
      key: "summary_use_main_language",
      value: true,
      table: "app_settings",
    },
  ] as const)(
    "persists and reloads $key=$value in $table",
    async ({ key, value, table }) => {
      await setSettingValues({
        [key]: value,
      } as Parameters<typeof setSettingValues>[0]);

      const [statement] = mocks.executeTransaction.mock.calls[0][0];
      expect(statement.sql).toContain(`INSERT INTO ${table}`);
      expect(statement.params[0]).toBe(key);

      const stored = parseSettingRows([
        {
          id: String(statement.params[0]),
          value_json: String(statement.params[1]),
        },
      ]);
      expect(stored.values[key]).toBe(value);
      expect(stored.hasValues.has(key)).toBe(true);
    },
  );

  it("maps the imported settings document into typed values", () => {
    const result = parseSettingRows([
      {
        id: "legacy_settings_document",
        value_json: JSON.stringify({
          general: {
            theme: "dark",
            save_recordings: false,
            consent_auto_send_chat: true,
            microphone_priority: ["USB Mic", "AirPods"],
          },
          language: {
            spoken_languages: ["en", "ko"],
          },
          notification: {
            ignored_platforms: ["com.example.video"],
          },
        }),
      },
    ]);

    expect(result.values.theme).toBe("dark");
    expect(result.values.audio_retention).toBe("none");
    expect(result.values.spoken_languages).toBe('["en","ko"]');
    expect(result.values.ignored_platforms).toBe('["com.example.video"]');
    expect(result.values.microphone_priority).toBe('["USB Mic","AirPods"]');
    expect(result.hasValues.has("theme")).toBe(true);
    expect(result.values.consent_auto_send_chat).toBe(true);
  });

  it("prefers valid direct rows and falls back from corrupt ones", () => {
    const result = parseSettingRows([
      {
        id: "legacy_settings_document",
        value_json: JSON.stringify({
          general: { theme: "dark", week_start: "monday" },
        }),
      },
      { id: "theme", value_json: JSON.stringify("light") },
      { id: "week_start", value_json: "not-json" },
    ]);

    expect(result.values.theme).toBe("light");
    expect(result.values.week_start).toBe("monday");
  });

  it("reads stored values as crates/settings-core does", () => {
    for (const [name, value, fromRow, fromOldFile] of normalizeCases) {
      const key = name as SettingKey;
      const read = (id: string, stored: unknown) =>
        parseSettingRows([{ id, value_json: JSON.stringify(stored) }]).values[
          key
        ] ?? null;
      const label = `${key} ${JSON.stringify(value)}`;
      expect(read(key, value), label).toBe(fromRow);
      const [section, field] = SETTING_DEFINITIONS[key].path;
      expect(
        read("legacy_settings_document", { [section]: { [field]: value } }),
        label,
      ).toBe(fromOldFile);
    }
  });

  it("recovers main-store values after settings document values and aliases", () => {
    const result = parseSettingRows([
      {
        id: "legacy_settings_document",
        value_json: JSON.stringify({
          general: { ai_language: "fr" },
          language: { spoken_languages: ["fr"] },
        }),
      },
      {
        id: "legacy_main_values_document",
        value_json: JSON.stringify({
          ai_language: "ko",
          spoken_languages: JSON.stringify(["ko"]),
          theme: "dark",
        }),
      },
    ]);

    expect(result.values.ai_language).toBe("fr");
    expect(result.values.spoken_languages).toBe('["fr"]');
    expect(result.values.theme).toBe("dark");
  });

  it("writes multiple independent values in one transaction", async () => {
    await setSettingValues({
      theme: "dark",
      notification_detect: false,
    });

    const statements = mocks.executeTransaction.mock.calls[0][0];
    expect(statements).toHaveLength(2);
    expect(statements[0].sql).toContain("INSERT INTO synced_preferences");
    expect(statements[0].sql).toContain("cloudsync_workspace_binding");
    expect(statements[0].sql).toContain("ON CONFLICT(id) DO UPDATE");
    expect(statements[0].params.slice(0, 2)).toEqual([
      "theme",
      JSON.stringify("dark"),
    ]);
    expect(statements[1].sql).toContain("INSERT INTO app_settings");
    expect(statements[1].params.slice(0, 2)).toEqual([
      "notification_detect",
      JSON.stringify(false),
    ]);
  });

  it("prefers the synced row over a stale device-local row", () => {
    const result = parseSettingRows([
      { id: "theme", value_json: JSON.stringify("light") },
      { id: "theme", value_json: JSON.stringify("dark") },
    ]);

    expect(result.values.theme).toBe("dark");
  });

  it("applies the automatic update policy when it changes", async () => {
    await setSettingValues({ automatic_updates: false });

    expect(mocks.setAutomaticUpdatesEnabled).toHaveBeenCalledWith(false);
  });

  it("ignores telemetry consent saved by older versions", async () => {
    mocks.execute.mockResolvedValue([
      { id: "telemetry_consent", value_json: JSON.stringify(false) },
      { id: "crash_reporting_consent", value_json: JSON.stringify(true) },
    ]);

    const result = await getStoredSettingValues();
    await initializeApplicationSettings();

    expect(result.hasValues.has("telemetry_consent" as never)).toBe(false);
    expect(
      mocks.executeTransaction.mock.calls
        .flatMap(([statements]) => statements)
        .some((statement) =>
          ["telemetry_consent", "crash_reporting_consent"].includes(
            String(statement.params[0]),
          ),
        ),
    ).toBe(false);
  });

  it("keeps the floating bar off after updating from a build that saved it on, until it is turned on again", async () => {
    const rows = new Map([
      ["floating_bar_enabled", JSON.stringify(true)],
      [
        "legacy_settings_document",
        JSON.stringify({ general: { floating_bar_enabled: true } }),
      ],
    ]);
    mocks.execute.mockImplementation(async () =>
      Array.from(rows, ([id, value_json]) => ({ id, value_json })),
    );
    mocks.executeTransaction.mockImplementation(async (statements) => {
      for (const statement of statements) {
        rows.set(String(statement.params[0]), String(statement.params[1]));
      }
      return [1];
    });
    const launch = async () => {
      await initializeApplicationSettings();
      return resolveConfigValue(
        "show_floating_bar",
        await getStoredSettingValues(),
      );
    };

    expect(await launch()).toBe(false);

    await setSettingValues({ show_floating_bar: true });

    expect(await launch()).toBe(true);
  });

  it("initializes languages from OS preferences", async () => {
    let rows: Array<{ id: string; value_json: string }> = [];
    mocks.execute.mockImplementation(async () => rows);
    mocks.executeTransaction.mockImplementation(async (statements) => {
      rows = statements.map((statement) => ({
        id: String(statement.params[0]),
        value_json: String(statement.params[1]),
      }));
      return statements.map(() => 1);
    });
    mocks.getPreferredLanguages.mockResolvedValue({
      status: "ok",
      data: ["ko", "en"],
    });

    await initializeApplicationSettings();

    const statements = mocks.executeTransaction.mock.calls[0][0];
    expect(statements.map((statement) => statement.params.slice(0, 2))).toEqual(
      [
        ["ai_language", JSON.stringify("ko")],
        ["spoken_languages", JSON.stringify(JSON.stringify(["en"]))],
      ],
    );
  });

  it("normalizes spoken languages previously populated from the OS", async () => {
    mocks.execute.mockResolvedValue([
      { id: "ai_language", value_json: JSON.stringify("ko") },
      {
        id: "spoken_languages",
        value_json: JSON.stringify(JSON.stringify(["ko", "en"])),
      },
    ]);
    mocks.getPreferredLanguages.mockResolvedValue({
      status: "ok",
      data: ["ko", "en"],
    });

    await initializeApplicationSettings();

    const statements = mocks.executeTransaction.mock.calls[0][0];
    expect(statements.map((statement) => statement.params.slice(0, 2))).toEqual(
      [["spoken_languages", JSON.stringify(JSON.stringify(["en"]))]],
    );
  });

  it("preserves an explicitly empty spoken language list", async () => {
    mocks.execute.mockResolvedValue([
      { id: "ai_language", value_json: JSON.stringify("ko") },
      {
        id: "spoken_languages",
        value_json: JSON.stringify(JSON.stringify([])),
      },
    ]);
    mocks.getPreferredLanguages.mockResolvedValue({
      status: "ok",
      data: ["ko", "en"],
    });

    await initializeApplicationSettings();

    expect(mocks.executeTransaction).not.toHaveBeenCalled();
  });

  it("repairs a selected external transcription provider with no model", async () => {
    let rows = [
      {
        id: "current_stt_provider",
        value_json: JSON.stringify("deepgram"),
      },
      { id: "current_stt_model", value_json: JSON.stringify("") },
    ];
    mocks.execute.mockImplementation(async () => rows);
    mocks.executeTransaction.mockImplementation(async (statements) => {
      rows = statements.map((statement) => ({
        id: String(statement.params[0]),
        value_json: String(statement.params[1]),
      }));
      return statements.map(() => 1);
    });

    await initializeApplicationSettings();

    const statements = mocks.executeTransaction.mock.calls[0][0];
    expect(statements.map((statement) => statement.params.slice(0, 2))).toEqual(
      [["current_stt_model", JSON.stringify("nova-3-general")]],
    );
  });

  it("migrates legacy summary instructions into the editable Auto format", async () => {
    let rows = [
      {
        id: "custom_summary_instructions",
        value_json: JSON.stringify(
          "Use the selected summary template for the summary structure and section headings.\n\nStart with decisions.\n\n{{ template }}",
        ),
      },
    ];
    mocks.execute.mockImplementation(async () => rows);
    mocks.executeTransaction.mockImplementation(async (statements) => {
      for (const statement of statements) {
        const id = String(statement.params[0]);
        const next = {
          id,
          value_json: String(statement.params[1]),
        };
        const index = rows.findIndex((row) => row.id === id);
        if (index === -1) rows.push(next);
        else rows[index] = next;
      }
      return statements.map(() => 1);
    });

    await initializeApplicationSettings();

    expect(mocks.getTemplateSource).toHaveBeenCalledWith("enhanceFormat");
    const statement = mocks.executeTransaction.mock.calls[0][0][0];
    expect(statement.params[0]).toBe("auto_summary_prompt");
    expect(JSON.parse(String(statement.params[1]))).toBe(`- Use Markdown.

Start with decisions.`);
  });

  it("does not overwrite an explicitly reset Auto format", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "custom_summary_instructions",
        value_json: JSON.stringify("Start with decisions."),
      },
      { id: "auto_summary_prompt", value_json: JSON.stringify("") },
    ]);

    await initializeApplicationSettings();

    expect(mocks.getTemplateSource).not.toHaveBeenCalled();
    expect(mocks.executeTransaction).not.toHaveBeenCalled();
  });

  it.each([
    "",
    "Use the selected summary template for the summary structure and section headings.\n\n{{ template }}",
  ])(
    "ignores legacy default-only summary instructions",
    async (instructions) => {
      mocks.execute.mockResolvedValue([
        {
          id: "custom_summary_instructions",
          value_json: JSON.stringify(instructions),
        },
      ]);

      await initializeApplicationSettings();

      expect(mocks.getTemplateSource).not.toHaveBeenCalled();
      expect(mocks.executeTransaction).not.toHaveBeenCalled();
    },
  );

  it("keeps legacy Jinja-like text literal in the migrated prompt", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "custom_summary_instructions",
        value_json: JSON.stringify("Group by {{ customer_name }}."),
      },
    ]);

    await initializeApplicationSettings();

    const statement = mocks.executeTransaction.mock.calls[0][0][0];
    expect(JSON.parse(String(statement.params[1]))).toContain(
      'Group by {{ "{{" }} customer_name }}.',
    );
  });

  it("leaves legacy instructions untouched when the prompt source is unavailable", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "custom_summary_instructions",
        value_json: JSON.stringify("Start with decisions."),
      },
    ]);
    mocks.getTemplateSource.mockRejectedValue(new Error("plugin unavailable"));

    await expect(initializeApplicationSettings()).resolves.toBeUndefined();

    expect(mocks.executeTransaction).not.toHaveBeenCalled();
  });

  it("updates against the latest SQLite value inside the write queue", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "personalization_dictionary_terms",
        value_json: JSON.stringify(JSON.stringify(["Anarlog"])),
      },
    ]);

    const next = await updateSettingValue(
      "personalization_dictionary_terms",
      (current) => JSON.stringify([...JSON.parse(current ?? "[]"), "Erebor"]),
    );

    expect(next).toBe(JSON.stringify(["Anarlog", "Erebor"]));
    const statement = mocks.executeTransaction.mock.calls[0][0][0];
    expect(statement.params.slice(0, 2)).toEqual([
      "personalization_dictionary_terms",
      JSON.stringify(next),
    ]);
  });

  it("writes several settings from what SQLite holds at their turn", async () => {
    mocks.execute.mockResolvedValue([
      {
        id: "personalization_dictionary_terms",
        value_json: JSON.stringify(JSON.stringify(["Anarlog"])),
      },
    ]);

    await updateSettingValues(({ values }) => ({
      personalization_dictionary_terms: JSON.stringify([
        ...JSON.parse(values.personalization_dictionary_terms ?? "[]"),
        "Erebor",
      ]),
      personalization_dictionary_replacements: "[]",
    }));

    expect(
      mocks.executeTransaction.mock.calls[0][0].map(
        (statement) => statement.params[1],
      ),
    ).toEqual([
      JSON.stringify(JSON.stringify(["Anarlog", "Erebor"])),
      JSON.stringify("[]"),
    ]);
  });
});
