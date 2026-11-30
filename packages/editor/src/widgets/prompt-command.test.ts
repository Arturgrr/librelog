import { EditorState, TextSelection } from "prosemirror-state";
import { describe, expect, it } from "vitest";

import { chatSchema } from "../chat/schema";
import { findPromptCommand, matchPrompts } from "./prompt-command";

function stateWith(text: string) {
  const doc = chatSchema.node("doc", null, [
    chatSchema.node("paragraph", null, text ? [chatSchema.text(text)] : []),
  ]);
  const state = EditorState.create({ doc });
  return state.apply(
    state.tr.setSelection(TextSelection.create(doc, text.length + 1)),
  );
}

describe("saved prompt menu", () => {
  it("opens only for a slash that starts the message, best matches first", () => {
    expect(findPromptCommand(stateWith("/td"))).toEqual({
      query: "td",
      from: 1,
      to: 4,
    });
    expect(findPromptCommand(stateWith("see /td"))).toBeNull();
    expect(findPromptCommand(stateWith("/tldr now"))).toBeNull();

    const prompts = [
      { id: "1", name: "standup", text: "" },
      { id: "2", name: "tldr", text: "" },
      { id: "3", name: "today", text: "" },
    ];
    expect(matchPrompts("t", prompts).map(({ name }) => name)).toEqual([
      "tldr",
      "today",
      "standup",
    ]);
  });
});
