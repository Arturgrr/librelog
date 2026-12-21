import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";

const execute = vi.hoisted(() => vi.fn());

vi.mock("~/db", () => ({ liveQueryClient: { execute } }));

import { buildSearchDictationsTool } from "./dictations";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

describe("search_dictations", () => {
  it("finds dictations by their words and date, newest first", async () => {
    const db = new DatabaseSync(":memory:");
    db.exec(`
      CREATE TABLE dictation_history (
        id TEXT, created_at TEXT, target_app_name TEXT,
        raw_text TEXT, final_text TEXT
      );
      INSERT INTO dictation_history VALUES
        ('a', '2026-12-01T10:00:00Z', 'Mail', 'budget', 'The budget is 100%.'),
        ('b', '2026-12-10T10:00:00Z', 'Slack', 'budget', 'Budget approved.'),
        ('c', '2026-12-11T10:00:00Z', 'Slack', 'lunch', 'Lunch at noon.');
    `);
    execute.mockImplementation((sql: string, params: string[]) =>
      Promise.resolve(db.prepare(sql).all(...params)),
    );
    const search = buildSearchDictationsTool();
    const run = (input: object) =>
      search.execute!(input as never, {} as never) as unknown as Promise<{
        results: { id: string }[];
      }>;

    expect((await run({ query: "budget" })).results.map((r) => r.id)).toEqual([
      "b",
      "a",
    ]);
    expect((await run({ query: "100%" })).results.map((r) => r.id)).toEqual([
      "a",
    ]);
    expect(
      (await run({ since: "2026-12-05" })).results.map((r) => r.id),
    ).toEqual(["c", "b"]);
    db.close();
  });
});
