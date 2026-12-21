import { describe, expect, test, vi } from "vitest";

vi.mock("@tauri-apps/api/event", () => ({ emitTo: vi.fn(), listen: vi.fn() }));
vi.mock("@anlg/plugin-windows", () => ({ commands: {} }));

import { answerPrompt, assistantQuestion } from "./answer-panel";

describe("a question for the assistant", () => {
  test("is what follows a greeting and the assistant's name", () => {
    expect(assistantQuestion("Hey Libby, what does SLA mean?", "Libby")).toBe(
      "what does SLA mean?",
    );
    expect(assistantQuestion("oi Lib Bot: quanto é 2+2?", "lib bot")).toBe(
      "quanto é 2+2?",
    );
  });

  test("needs the greeting, the whole name and something to ask", () => {
    expect(assistantQuestion("Libby, what is it?", "Libby")).toBeNull();
    expect(assistantQuestion("Hey Lib, what is it?", "Libby")).toBeNull();
    expect(assistantQuestion("Hey Libby.", "Libby")).toBeNull();
    expect(assistantQuestion("Hey Libby, what?", "")).toBeNull();
  });
});

describe("the answer prompt", () => {
  test("carries the selection and a different clipboard as data", () => {
    const prompt = answerPrompt("what is this?", {
      selection: "const x = 1",
      clipboard: "hello",
    });
    expect(prompt).toBe(
      "<selection>\nconst x = 1\n</selection>\n\n<clipboard>\nhello\n</clipboard>\n\n<question>\nwhat is this?\n</question>",
    );
  });

  test("leaves out a clipboard that repeats the selection", () => {
    expect(
      answerPrompt("why?", { selection: "same", clipboard: "same" }),
    ).not.toContain("<clipboard>");
  });
});
