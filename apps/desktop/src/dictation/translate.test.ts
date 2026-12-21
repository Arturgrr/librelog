import { MockLanguageModelV3 } from "ai/test";
import { describe, expect, test } from "vitest";

import { TranslationFailed, translateDictation } from "./translate";

function answer(text: string) {
  return {
    content: [{ type: "text" as const, text }],
    finishReason: { unified: "stop" as const, raw: "stop" },
    usage: {
      inputTokens: { total: 4, noCache: 4, cacheRead: 0, cacheWrite: 0 },
      outputTokens: { total: 2, text: 2, reasoning: 0 },
    },
    warnings: [],
  };
}

describe("translating a dictation", () => {
  test("types the model's translation into the chosen language", async () => {
    let system = "";
    const model = new MockLanguageModelV3({
      doGenerate: async (options) => {
        const first = options.prompt[0];
        system = first?.role === "system" ? first.content : "";
        return answer("  We ship on Friday.  ");
      },
    });
    await expect(
      translateDictation({
        model,
        text: "Entregamos na sexta.",
        target: "en",
        deadlineMs: 1_000,
      }),
    ).resolves.toBe("We ship on Friday.");
    expect(system).toContain("into English");
  });

  test("falls back when there is no model", async () => {
    await expect(
      translateDictation({
        model: null,
        text: "Oi",
        target: "en",
        deadlineMs: 1_000,
      }),
    ).rejects.toBeInstanceOf(TranslationFailed);
  });

  test("falls back when the model answers instead of translating", async () => {
    const model = new MockLanguageModelV3({
      doGenerate: async () => answer("Sure! ".repeat(100)),
    });
    await expect(
      translateDictation({
        model,
        text: "Oi",
        target: "en",
        deadlineMs: 1_000,
      }),
    ).rejects.toBeInstanceOf(TranslationFailed);
  });

  test("falls back when the model is too slow, without waiting for it", async () => {
    const model = new MockLanguageModelV3({
      doGenerate: () => new Promise(() => {}),
    });
    await expect(
      translateDictation({ model, text: "Oi", target: "en", deadlineMs: 20 }),
    ).rejects.toBeInstanceOf(TranslationFailed);
  });

  test("leaves empty text alone", async () => {
    await expect(
      translateDictation({
        model: null,
        text: " ",
        target: "en",
        deadlineMs: 1,
      }),
    ).resolves.toBe(" ");
  });
});
