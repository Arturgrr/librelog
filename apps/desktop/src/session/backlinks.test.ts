import { createRequire } from "node:module";
import { describe, expect, it, vi } from "vitest";

vi.mock("~/db", () => ({ useLiveQuery: vi.fn() }));

import { BACKLINKS_SQL } from "./backlinks";

const { DatabaseSync } = createRequire(import.meta.url)("node:sqlite");

function mention(id: string) {
  return JSON.stringify({
    type: "doc",
    content: [
      {
        type: "paragraph",
        content: [{ type: "mention-@", attrs: { id, type: "session" } }],
      },
    ],
  });
}

describe("BACKLINKS_SQL", () => {
  it("finds live notes that mention the note, once each", () => {
    const db = new DatabaseSync(":memory:");
    db.exec(`
      CREATE TABLE sessions (id TEXT, title TEXT, created_at TEXT, deleted_at TEXT);
      CREATE TABLE session_documents (session_id TEXT, kind TEXT, body TEXT, deleted_at TEXT);
    `);
    const session = db.prepare("INSERT INTO sessions VALUES (?, ?, ?, ?)");
    session.run("target", "Target", "2026-01-01", null);
    session.run("a", "A", "2026-01-02", null);
    session.run("b", "B", "2026-01-03", null);
    session.run("gone", "Gone", "2026-01-04", "2026-01-05");
    const document = db.prepare(
      "INSERT INTO session_documents VALUES (?, ?, ?, ?)",
    );
    document.run("a", "note", mention("target"), null);
    document.run("a", "summary", mention("target"), null);
    document.run("b", "note", mention("other"), null);
    document.run("gone", "note", mention("target"), null);
    document.run("target", "note", mention("target"), null);

    expect(db.prepare(BACKLINKS_SQL).all("target")).toEqual([
      { id: "a", title: "A", created_at: "2026-01-02" },
    ]);
  });
});
