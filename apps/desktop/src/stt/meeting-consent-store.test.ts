import { createRequire } from "node:module";
import { beforeEach, describe, expect, test, vi } from "vitest";

const mocks = vi.hoisted(() => ({ execute: vi.fn() }));

vi.mock("~/db", () => ({
  liveQueryClient: { execute: mocks.execute },
  executeTransaction: vi.fn(),
}));

import {
  DISCLOSURE_COVERS_MS,
  hasSentDisclosure,
} from "./meeting-consent-store";

const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite",
) as typeof import("node:sqlite");

let database: InstanceType<typeof DatabaseSync>;

function attempt(sessionId: string, attemptedAt: number, delivery = "sent") {
  database
    .prepare(
      "INSERT INTO session_disclosure_attempts (id, session_id, attempted_at, delivery) VALUES (?, ?, ?, ?)",
    )
    .run(
      crypto.randomUUID(),
      sessionId,
      new Date(attemptedAt).toISOString(),
      delivery,
    );
}

beforeEach(() => {
  database = new DatabaseSync(":memory:");
  database.exec(`
    CREATE TABLE session_disclosure_attempts (
      id TEXT PRIMARY KEY, session_id TEXT NOT NULL,
      attempted_at TEXT NOT NULL, delivery TEXT NOT NULL
    );
  `);
  mocks.execute.mockImplementation(async (sql: string, params: string[]) =>
    database.prepare(sql).all(...params),
  );
});

describe("hasSentDisclosure", () => {
  test("covers a resumed recording of the meeting, not a call days later in the same note", async () => {
    const now = Date.parse("2026-11-29T12:00:00Z");
    attempt("today", now - 60 * 60 * 1000);
    attempt("last-month", now - DISCLOSURE_COVERS_MS - 1);
    attempt("failed", now, "not_sent");

    expect(await hasSentDisclosure("today", now)).toBe(true);
    expect(await hasSentDisclosure("last-month", now)).toBe(false);
    expect(await hasSentDisclosure("failed", now)).toBe(false);
  });
});
