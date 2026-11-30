import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";

import {
  groundedMeetingTerms,
  loadRecentMeetingTranscripts,
} from "./meeting-terms";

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
      database.current!.prepare(sql).all(...(params as number[])),
  },
}));
vi.mock("~/session/content-queries", () => ({
  loadSessionContentSnapshot: async (id: string) => ({
    transcripts: [{ words: [{ text: `Words of ${id}` }] }],
  }),
}));

describe("loadRecentMeetingTranscripts", () => {
  it("leaves sensitive meetings out of what is sent for suggestions", async () => {
    database.current = new DatabaseSync(":memory:");
    database.current.exec(`
      CREATE TABLE sessions (
        id TEXT, created_at TEXT, deleted_at TEXT, sensitive INTEGER NOT NULL DEFAULT 0
      );
      CREATE TABLE transcripts (session_id TEXT, deleted_at TEXT, words_json TEXT);
      INSERT INTO sessions VALUES ('standup', '2026-11-02', NULL, 0),
        ('review', '2026-11-03', NULL, 1);
      INSERT INTO transcripts VALUES ('standup', NULL, '[{}]'), ('review', NULL, '[{}]');
    `);
    expect(await loadRecentMeetingTranscripts()).toEqual(["Words of standup"]);
  });
});

describe("groundedMeetingTerms", () => {
  it("keeps only terms and spellings the transcript backs, and only new spellings for listed terms", () => {
    const transcript =
      "Ask Arthur GR about the super base migration and the Kubernetes rollout with Supabase.";
    expect(
      groundedMeetingTerms(
        [
          { term: "Arturgrr", soundsLike: ["arthur gr", "artur"] },
          { term: "Supabase", soundsLike: ["super base", "supa base"] },
          { term: "Kubernetes", soundsLike: [] },
          { term: "Zanzibar", soundsLike: ["zanzi bar"] },
          { term: "Helm", soundsLike: [] },
          { term: "rollout", soundsLike: [] },
        ],
        transcript,
        [{ term: "supabase", soundsLike: ["supa base"] }],
        ["Rollout"],
      ),
    ).toEqual([
      { term: "Arturgrr", soundsLike: ["arthur gr"], listed: false },
      { term: "supabase", soundsLike: ["super base"], listed: true },
      { term: "Kubernetes", soundsLike: [], listed: false },
    ]);
  });
});
