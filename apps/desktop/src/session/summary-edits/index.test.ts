import { beforeEach, describe, expect, it, vi } from "vitest";

import { json2md, md2json } from "@anlg/editor/markdown";

const mocks = vi.hoisted(() => ({
  execute: vi.fn(),
  executeTransaction: vi.fn(),
  focused: vi.fn(() => false),
}));

vi.mock("~/db", () => ({
  liveQueryClient: { execute: mocks.execute },
  executeTransaction: mocks.executeTransaction,
  useLiveQuery: vi.fn(),
}));
vi.mock("~/session/editor-activity", () => ({
  flushCanonicalSessionEditorChanges: vi.fn(() => Promise.resolve()),
  isSummaryEditorFocused: mocks.focused,
}));

import { applySummaryEdit, undoSummaryEdit } from ".";

const body = (markdown: string) => JSON.stringify(md2json(markdown));
const TURN = Date.parse("2026-12-24T10:00:00.000Z");

describe("summary edits from the chat", () => {
  let summary: Record<string, string>;
  let edit: Record<string, string> | undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    mocks.focused.mockReturnValue(false);
    summary = {
      body: body("# Launch\n\nShip on Friday."),
      body_format: "prosemirror_json",
      generation: "{}",
      updated_at: "2026-12-24T09:00:00.000Z",
      title: "Launch",
    };
    edit = undefined;
    mocks.execute.mockImplementation(async (sql: string) =>
      sql.includes("FROM summary_edits") ? (edit ? [edit] : []) : [summary],
    );
  });

  const apply = () =>
    applySummaryEdit({
      sessionId: "session-1",
      enhancedNoteId: "summary-1",
      markdown: "# Launch\n\nShip on Monday.",
      turnStartedAt: TURN,
    });

  it("asks for a review instead of replacing what the person wrote after the chat read it", async () => {
    summary.updated_at = "2026-12-24T10:00:05.000Z";
    await expect(apply()).resolves.toEqual({ type: "needs_review" });

    summary.updated_at = "2026-12-24T09:00:00.000Z";
    mocks.focused.mockReturnValue(true);
    await expect(apply()).resolves.toEqual({ type: "needs_review" });
    expect(mocks.executeTransaction).not.toHaveBeenCalled();
  });

  it("writes over the summary it read, and undoes only its own change", async () => {
    const before = summary.body;
    await expect(apply()).resolves.toMatchObject({ type: "applied" });
    const [update, , insert] = mocks.executeTransaction.mock.calls[0][0];
    expect(update.params[3]).toBe(before);
    expect(update.expectedRowsAffected).toBe(1);

    edit = {
      id: "edit-1",
      session_id: "session-1",
      document_id: "summary-1",
      before_body: insert.params[3],
      after_body: insert.params[4],
      status: "applied",
    };
    summary.body = body("# Launch\n\nShip on Monday.\n\nMy own line.");
    await expect(undoSummaryEdit("edit-1")).resolves.toBe("undone");
    const undone = mocks.executeTransaction.mock.calls[1][0][0].params[0];
    expect(json2md(JSON.parse(undone)).trim()).toBe(
      "# Launch\n\nShip on Friday.\n\nMy own line.",
    );
  });
});
