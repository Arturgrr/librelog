import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { createRequire } from "node:module";
import { afterEach, expect, it, vi } from "vitest";

import { SettingsRecovery } from "./recovery";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

const database = vi.hoisted(() => ({
  current: null as InstanceType<
    typeof import("node:sqlite").DatabaseSync
  > | null,
}));

vi.mock("~/db", () => ({
  liveQueryClient: {
    execute: async (sql: string, params: unknown[]) =>
      database.current!.prepare(sql).all(...(params as string[])),
  },
  executeTransaction: async (
    statements: { sql: string; params: unknown[] }[],
  ) => {
    for (const { sql, params } of statements) {
      database.current!.prepare(sql).run(...(params as string[]));
    }
  },
}));
vi.mock("~/session/components/note-input/transcript/actions", () => ({
  useRegenerateTranscript: () => async () => {},
}));
const summaries = vi.hoisted(() => ({ started: [] as string[] }));
// Like the enhancer while automatic summaries are off: only a summary asked
// for by hand starts.
vi.mock("~/services/enhancer", () => ({
  getEnhancerService: () => ({
    requestAutoEnhance: async (
      sessionId: string,
      _mode: string,
      { manual = false }: { manual?: boolean } = {},
    ) => {
      if (manual) summaries.started.push(sessionId);
    },
  }),
}));
vi.mock("~/store/zustand/tabs", () => ({ useTabs: () => () => {} }));
vi.mock("~/stt/contexts", () => ({ useListener: () => false }));

afterEach(cleanup);

it("lists failed imports and stuck summaries, and a dismissed summary stops retrying", async () => {
  database.current = new DatabaseSync(":memory:");
  database.current.exec(`
    CREATE TABLE sessions (id TEXT, title TEXT, deleted_at TEXT);
    CREATE TABLE app_settings (id TEXT PRIMARY KEY, value_json TEXT, updated_at TEXT);
    CREATE TABLE session_attachments (
      session_id TEXT, source_type TEXT, source_id TEXT, metadata_json TEXT,
      updated_at TEXT, deleted_at TEXT
    );
    CREATE TABLE local_recording_import_jobs (
      id TEXT, meeting_id TEXT, processing_status TEXT, summary_status TEXT,
      error TEXT, updated_at INTEGER
    );
    INSERT INTO sessions VALUES ('memo', 'Phone memo', NULL),
      ('standup', 'Standup', NULL), ('fresh', 'Just ended', NULL);
    INSERT INTO local_recording_import_jobs VALUES
      ('job', 'memo', 'failed', 'pending', 'transcribing failed', unixepoch());
    INSERT INTO app_settings VALUES
      ('auto_enhance_pending:standup', '{}', '2020-01-01T00:00:00.000Z'),
      ('auto_enhance_pending:fresh', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
  `);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SettingsRecovery />
    </QueryClientProvider>,
  );

  expect(await screen.findByText("Phone memo")).toBeTruthy();
  expect(screen.getByText("Standup")).toBeTruthy();
  expect(screen.queryByText("Just ended")).toBeNull();

  const standup = screen.getByText("Standup").closest("li")!;
  fireEvent.click(
    Array.from(standup.querySelectorAll("button")).find(
      (button) => button.textContent === "Dismiss",
    )!,
  );

  await vi.waitFor(() => expect(screen.queryByText("Standup")).toBeNull());
  expect(
    database.current
      .prepare(
        "SELECT id FROM app_settings WHERE id LIKE 'auto_enhance_pending:%'",
      )
      .all(),
  ).toEqual([{ id: "auto_enhance_pending:fresh" }]);
});

it("retries an import's failed summary even while automatic summaries are off, then lists it no more", async () => {
  database.current = new DatabaseSync(":memory:");
  database.current.exec(`
    CREATE TABLE sessions (id TEXT, title TEXT, deleted_at TEXT);
    CREATE TABLE app_settings (id TEXT PRIMARY KEY, value_json TEXT, updated_at TEXT);
    CREATE TABLE session_attachments (
      session_id TEXT, source_type TEXT, source_id TEXT, metadata_json TEXT,
      updated_at TEXT, deleted_at TEXT
    );
    CREATE TABLE local_recording_import_jobs (
      id TEXT, meeting_id TEXT, processing_status TEXT, summary_status TEXT,
      error TEXT, updated_at INTEGER
    );
    INSERT INTO sessions VALUES ('memo', 'Phone memo', NULL);
    INSERT INTO local_recording_import_jobs VALUES
      ('job', 'memo', 'failed', 'failed', 'summarizing failed', unixepoch());
  `);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SettingsRecovery />
    </QueryClientProvider>,
  );

  fireEvent.click(await screen.findByText("Try again"));

  await vi.waitFor(() => expect(screen.queryByText("Phone memo")).toBeNull());
  expect(summaries.started).toEqual(["memo"]);
});
