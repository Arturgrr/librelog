import { describe, expect, it } from "vitest";

import {
  typedTextReplacement,
  typedTextRequest,
  type RefineOptions,
} from "./refine";

const options: RefineOptions = {
  cleanup: false,
  voiceEdit: true,
  context: false,
  replacements: [{ from: "work mail", to: "john@example.com" }],
  vocabulary: [],
  spoken: {
    languages: ["en"],
    fillers: true,
    formatting: true,
    symbols: true,
  },
  instructions: "  Keep it short. ",
  deadlineMs: 10_000,
  voicePrompt: true,
  voicePromptPhrase: "",
  style: "polished",
  neutralVoice: false,
  assistantName: "",
};

describe("typed text", () => {
  it("cleans up the selection as a dictation, without spoken commands or rewrite phrases", () => {
    const request = typedTextRequest({
      operationId: "op",
      selection: "  send it to work mail \n",
      terms: ["Librelog"],
      options,
      field: null,
      modelReady: true,
    });
    expect(request).toMatchObject({
      text: "send it to work mail",
      selection: null,
      policy: { cleanup: true, voiceEdit: false },
      modelReady: true,
      terms: ["Librelog"],
      replacements: options.replacements,
      instructions: "Keep it short.",
      deadlineMs: 10_000,
      spoken: null,
      voicePrompt: null,
      stopPhrase: null,
      style: { style: "polished", languages: ["en"] },
    });
  });

  it("keeps the selection's edge whitespace and skips a result that changes nothing", () => {
    expect(
      typedTextReplacement("  we ship friday\n", {
        type: "cleaned",
        text: "We ship Friday.",
      }),
    ).toBe("  We ship Friday.\n");
    expect(
      typedTextReplacement(" We ship Friday.", {
        type: "raw",
        text: "We ship Friday.",
        reason: "noModel",
      }),
    ).toBeNull();
    expect(typedTextReplacement("x", { type: "empty" })).toBeNull();
  });
});
