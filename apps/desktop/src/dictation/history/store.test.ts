import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");
type Params = import("node:sqlite").SQLInputValue[];

const mocks = vi.hoisted(() => ({
  db: null as unknown as import("node:sqlite").DatabaseSync,
  settings: {} as Record<string, unknown>,
  keepHistoryAudio: vi.fn(),
  deleteHistoryAudio: vi.fn(),
  pruneHistoryAudio: vi.fn(),
}));

vi.mock("~/db", () => ({
  liveQueryClient: {
    execute: async (sql: string, params: Params = []) =>
      mocks.db.prepare(sql).all(...params),
  },
  executeTransaction: async (statements: { sql: string; params: Params }[]) =>
    statements.map(({ sql, params }) =>
      Number(mocks.db.prepare(sql).run(...params).changes),
    ),
}));

vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: async () => ({
    values: mocks.settings,
    hasValues: new Set(Object.keys(mocks.settings)),
  }),
  useStoredSettingValues: vi.fn(),
}));

vi.mock("@anlg/plugin-dictation", () => ({
  commands: {
    keepHistoryAudio: mocks.keepHistoryAudio,
    deleteHistoryAudio: mocks.deleteHistoryAudio,
    pruneHistoryAudio: mocks.pruneHistoryAudio,
  },
}));

import {
  deleteDictations,
  importDictations,
  latestDictation,
  previewDictationImport,
  purgeExpiredDictations,
  recentDictations,
  recordDictation,
  replaceDictationFinalText,
  replaceDictationText,
  restoreDictationVersion,
  setDictationPinned,
} from "./store";

const DAY_MS = 24 * 60 * 60 * 1000;

function dictation(id: string, overrides: Record<string, unknown> = {}) {
  return {
    id,
    createdAt: new Date().toISOString(),
    durationMs: 1200,
    targetApp: { name: "Notes", id: "com.apple.Notes" },
    provider: "soniqo",
    model: "soniqo-parakeet-batch",
    language: "en",
    rawText: `um ${id}`,
    finalText: `${id}.`,
    inserted: true,
    audioPath: `/tmp/librelog-dictation-${id}.wav`,
    ...overrides,
  };
}

function rows() {
  return mocks.db
    .prepare(
      "SELECT id, raw_text, final_text, model, inserted, audio_path, versions_json FROM dictation_history ORDER BY created_at, id",
    )
    .all() as {
    id: string;
    raw_text: string;
    final_text: string;
    model: string;
    inserted: number;
    audio_path: string | null;
    versions_json: string;
  }[];
}

describe("dictation history store", () => {
  beforeEach(() => {
    mocks.db = new DatabaseSync(":memory:");
    for (const migration of [
      "20261111120000_dictation_history",
      "20261129120000_dictation_history_kind",
      "20261221120000_dictation_history_pins_and_timings",
    ])
      mocks.db.exec(
        readFileSync(
          resolve(
            process.cwd(),
            `../../crates/db-app/migrations/${migration}.sql`,
          ),
          "utf8",
        ),
      );
    mocks.settings = {};
    mocks.keepHistoryAudio.mockImplementation(async (id: string) => ({
      status: "ok",
      data: `${id}.wav`,
    }));
    mocks.deleteHistoryAudio.mockResolvedValue({ status: "ok", data: null });
    mocks.pruneHistoryAudio.mockResolvedValue({ status: "ok", data: null });
  });

  afterEach(() => {
    mocks.db.close();
    vi.clearAllMocks();
  });

  it("records every dictation that produced text, even one that was not inserted", async () => {
    await recordDictation(dictation("failed", { inserted: false }));

    expect(rows()).toMatchObject([
      { id: "failed", final_text: "failed.", inserted: 0, audio_path: null },
    ]);
    await expect(latestDictation()).resolves.toEqual({
      id: "failed",
      text: "failed.",
      rawText: "um failed",
    });
  });

  it("keeps a cancelled dictation's audio without its text, marked cancelled, to transcribe later", async () => {
    await recordDictation(
      dictation("cancelled", { cancelled: true, inserted: false }),
    );

    expect(rows()).toMatchObject([
      {
        id: "cancelled",
        raw_text: "",
        final_text: "",
        audio_path: "cancelled.wav",
      },
    ]);
    expect(
      mocks.db.prepare("SELECT kind FROM dictation_history").get(),
    ).toEqual({ kind: "cancelled" });
    await expect(latestDictation()).resolves.toBeNull();
  });

  it("never offers a failed voice edit's spoken instruction as the latest dictation", async () => {
    const earlier = new Date(Date.now() - 1_000).toISOString();
    await recordDictation(dictation("typed", { createdAt: earlier }));
    await recordDictation(
      dictation("edit", {
        rawText: "make it Friday",
        finalText: "",
        inserted: false,
      }),
    );

    expect(rows().map((row) => row.id)).toEqual(["typed", "edit"]);
    await expect(latestDictation()).resolves.toMatchObject({
      id: "typed",
      text: "typed.",
    });
  });

  it("offers the five newest dictations with text, past failed transcriptions and voice edits", async () => {
    const at = (seconds: number) =>
      new Date(Date.now() - (60 - seconds) * 1_000).toISOString();
    for (const [index, id] of ["d1", "d2", "d3", "d4", "d5", "d6"].entries()) {
      await recordDictation(dictation(id, { createdAt: at(index * 2) }));
    }
    await recordDictation(
      dictation("edit", {
        createdAt: at(13),
        rawText: "make it Friday",
        finalText: "",
        inserted: false,
      }),
    );
    await recordDictation(
      dictation("silent", {
        createdAt: at(14),
        rawText: "",
        finalText: "",
        inserted: false,
      }),
    );

    await expect(recentDictations(5)).resolves.toEqual(
      ["d6", "d5", "d4", "d3", "d2"].map((id) => ({
        id,
        text: `${id}.`,
        rawText: `um ${id}`,
      })),
    );
  });

  it("keeps a dictation that failed to transcribe with its audio for a day, and retrying it makes its text the latest", async () => {
    const failed = (id: string, createdAt = new Date().toISOString()) =>
      recordDictation(
        dictation(id, {
          rawText: "",
          finalText: "",
          inserted: false,
          createdAt,
        }),
      );
    await expect(failed("retried")).resolves.toEqual({ audioKept: true });
    await failed("stale", new Date(Date.now() - 2 * DAY_MS).toISOString());
    await expect(latestDictation()).resolves.toBeNull();

    await replaceDictationText("retried", {
      text: "Recovered words",
      provider: "soniqo",
      model: "soniqo-parakeet-batch",
      language: "en",
    });
    expect(rows().find((row) => row.id === "retried")).toMatchObject({
      final_text: "Recovered words",
      audio_path: null,
      versions_json: "[]",
    });
    expect(mocks.deleteHistoryAudio).toHaveBeenCalledWith(["retried.wav"]);
    await expect(latestDictation()).resolves.toMatchObject({
      id: "retried",
      text: "Recovered words",
    });

    mocks.settings.dictation_history_retention = "forever";
    await purgeExpiredDictations();
    expect(rows().map((row) => row.id)).toEqual(["retried"]);
  });

  it("never saves a dictation, or its audio, from an app kept out of the history", async () => {
    mocks.settings = {
      dictation_history_keep_audio: true,
      dictation_history_excluded_apps: JSON.stringify([" 1Password.app "]),
    };
    const vault = { name: "1Password", id: "com.1password.1password" };
    await expect(
      recordDictation(dictation("secret", { targetApp: vault })),
    ).resolves.toEqual({ audioKept: false });
    await recordDictation(dictation("note"));

    expect(rows().map((row) => row.id)).toEqual(["note"]);
  });

  it("imports another app's dictations once, and only what the history keeps", async () => {
    mocks.settings = {
      dictation_history_retention: "week",
      dictation_history_max_count: 2,
      dictation_history_excluded_apps: JSON.stringify(["com.apple.mail"]),
    };
    const now = Date.now();
    const outside = (id: string, days: number, appName: string | null) => ({
      id,
      createdAt: now - days * DAY_MS,
      rawText: `um ${id}`,
      finalText: `${id}.`,
      appName,
      language: null,
    });
    const found = [
      outside("old", 30, null),
      outside("secret", 1, "com.apple.mail"),
      outside("third", 3, null),
      outside("second", 2, null),
      outside("first", 1, "com.apple.Notes"),
    ];
    const plan = await previewDictationImport(found, now);
    expect(plan.fresh.map((entry) => entry.id)).toEqual(["first", "second"]);
    expect(plan).toMatchObject({ tooOld: 1, excluded: 1, overLimit: 1 });
    expect(rows()).toEqual([]);

    await expect(importDictations(found, "Wispr Flow", now)).resolves.toBe(2);
    await expect(importDictations(found, "Wispr Flow", now)).resolves.toBe(0);
    await purgeExpiredDictations(now);
    expect(rows()).toMatchObject([
      { id: "second", model: "Wispr Flow" },
      { id: "first", raw_text: "um first", final_text: "first." },
    ]);

    const renamed = { ...outside("anew", 1, null), formerId: "first" };
    mocks.settings = {};
    await expect(previewDictationImport([renamed], now)).resolves.toMatchObject(
      { alreadyHere: 1, fresh: [] },
    );

    mocks.settings = { privacy_mode: true };
    await expect(
      importDictations([outside("private", 0, null)], "Wispr Flow", now),
    ).resolves.toBe(0);
  });

  it("saves no dictation, or its audio, while Privacy Mode is on", async () => {
    mocks.settings = { dictation_history_keep_audio: true, privacy_mode: true };
    await expect(recordDictation(dictation("private"))).resolves.toEqual({
      audioKept: false,
    });
    mocks.settings = {};
    await recordDictation(dictation("after"));

    expect(rows().map((row) => row.id)).toEqual(["after"]);
  });

  it("moves the audio only while keep-audio is on, and says when the caller must not discard it", async () => {
    mocks.settings = { dictation_history_keep_audio: true };
    await expect(recordDictation(dictation("kept"))).resolves.toEqual({
      audioKept: true,
    });
    mocks.keepHistoryAudio.mockResolvedValueOnce({
      status: "error",
      error: "unknown voice recording",
    });
    await expect(recordDictation(dictation("refused"))).resolves.toEqual({
      audioKept: false,
    });

    expect(rows().map((row) => [row.id, row.audio_path])).toEqual([
      ["kept", "kept.wav"],
      ["refused", null],
    ]);
  });

  it("deletes the selected dictations, then their kept audio, even when the audio can't be deleted", async () => {
    mocks.settings = { dictation_history_keep_audio: true };
    for (const id of ["a", "b", "c"]) await recordDictation(dictation(id));
    mocks.settings = {};
    await recordDictation(dictation("text-only"));
    mocks.deleteHistoryAudio.mockResolvedValueOnce({
      status: "error",
      error: "permission denied",
    });
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});

    await deleteDictations(["a", "c", "text-only"]);

    expect(rows().map((row) => row.id)).toEqual(["b"]);
    expect(mocks.deleteHistoryAudio).toHaveBeenCalledWith(["a.wav", "c.wav"]);
    quiet.mockRestore();
  });

  it("purges expired dictations and their audio, but expires nothing while history is off", async () => {
    mocks.settings = { dictation_history_keep_audio: true };
    const old = new Date(Date.now() - 2 * DAY_MS).toISOString();
    await recordDictation(dictation("old", { createdAt: old }));
    await recordDictation(dictation("new"));

    mocks.settings.dictation_history_retention = "day";
    await purgeExpiredDictations();
    expect(rows().map((row) => row.id)).toEqual(["new"]);
    expect(mocks.pruneHistoryAudio).toHaveBeenLastCalledWith(["new.wav"]);

    mocks.settings.dictation_history_retention = "off";
    await expect(recordDictation(dictation("ignored"))).resolves.toEqual({
      audioKept: false,
    });
    mocks.db
      .prepare("UPDATE dictation_history SET created_at = ?")
      .run(new Date(0).toISOString());
    await purgeExpiredDictations();
    expect(rows().map((row) => row.id)).toEqual(["new"]);
    await expect(latestDictation()).resolves.toBeNull();
  });

  it("keeps pinned dictations past the retention and the size limit, and saves timings", async () => {
    const old = new Date(Date.now() - 2 * DAY_MS).toISOString();
    await recordDictation(
      dictation("pinned", { createdAt: old, transcribeMs: 812.4 }),
    );
    await recordDictation(
      dictation("old", {
        createdAt: new Date(Date.now() - DAY_MS / 2).toISOString(),
      }),
    );
    await recordDictation(dictation("middle", { refineMs: 1500 }));
    await recordDictation(dictation("new"));
    await setDictationPinned("pinned", true);

    mocks.settings = {
      dictation_history_retention: "day",
      dictation_history_max_count: 2,
    };
    await purgeExpiredDictations();
    expect(rows().map((row) => row.id)).toEqual(["pinned", "middle", "new"]);
    const timings = mocks.db
      .prepare(
        "SELECT id, transcribe_ms, refine_ms FROM dictation_history ORDER BY id",
      )
      .all();
    expect(timings).toEqual([
      { id: "middle", transcribe_ms: null, refine_ms: 1500 },
      { id: "new", transcribe_ms: null, refine_ms: null },
      { id: "pinned", transcribe_ms: 812, refine_ms: null },
    ]);
  });

  it("restores a version with its own texts and model, and keeps only the five newest", async () => {
    await recordDictation(dictation("entry"));
    const again = (index: number) =>
      replaceDictationText("entry", {
        text: `take ${index}`,
        provider: "soniqo",
        model: `model-${index}`,
        language: "en",
      });
    const versions = () =>
      (JSON.parse(rows()[0].versions_json) as { model: string }[]).map(
        (version) => version.model,
      );

    await again(1);
    await restoreDictationVersion("entry", 0);
    expect(rows()[0]).toMatchObject({
      raw_text: "um entry",
      final_text: "entry.",
      model: "soniqo-parakeet-batch",
    });
    expect(versions()).toEqual(["model-1"]);

    for (const index of [2, 3, 4, 5, 6]) await again(index);
    expect(rows()[0]).toMatchObject({
      raw_text: "take 6",
      final_text: "take 6",
      model: "model-6",
    });
    expect(versions()).toEqual([
      "model-5",
      "model-4",
      "model-3",
      "model-2",
      "soniqo-parakeet-batch",
    ]);
  });

  it("keeps the transcript when cleanup runs again, and the old final text as a version", async () => {
    await recordDictation(dictation("entry"));
    await replaceDictationFinalText("entry", "Entry, cleaned again.");

    expect(rows()[0]).toMatchObject({
      raw_text: "um entry",
      final_text: "Entry, cleaned again.",
      model: "soniqo-parakeet-batch",
    });
    expect(
      (JSON.parse(rows()[0].versions_json) as { final_text: string }[]).map(
        (version) => version.final_text,
      ),
    ).toEqual(["entry."]);
  });
});
