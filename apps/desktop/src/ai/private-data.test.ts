import { generateText, streamText } from "ai";
import { MockLanguageModelV3, simulateReadableStream } from "ai/test";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  values: {} as Record<string, unknown>,
  redact: vi.fn(),
}));

vi.mock("@anlg/plugin-misc", () => ({
  commands: { redactPrivateData: mocks.redact },
}));
vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: async () => ({
    values: mocks.values,
    hasValues: new Set(Object.keys(mocks.values)),
  }),
}));

import { withPrivateDataHidden } from "./private-data";

const CARD = "4111 1111 1111 1111";
const PASSWORD = 'a"b';

const usage = {
  inputTokens: {
    total: 1,
    noCache: 1,
    cacheRead: undefined,
    cacheWrite: undefined,
  },
  outputTokens: { total: 1, text: 1, reasoning: undefined },
};
const finishReason = { unified: "stop", raw: "stop" } as const;

describe("withPrivateDataHidden", () => {
  beforeEach(() => {
    mocks.values = {};
    mocks.redact.mockReset();
    mocks.redact.mockImplementation(async (texts: string[]) => ({
      status: "ok",
      data: {
        texts: texts.map((text) =>
          text.split(CARD).join("[CARD 1]").split(PASSWORD).join("[SECRET 1]"),
        ),
        replacements: [
          { label: "[CARD 1]", value: CARD },
          { label: "[SECRET 1]", value: PASSWORD },
        ],
      },
    }));
  });

  it("sends labels and gives back the values, also in a tool call's JSON", async () => {
    const model = new MockLanguageModelV3({
      doGenerate: async () => ({
        content: [
          { type: "text", text: "Paid with [CARD 1]." },
          {
            type: "tool-call",
            toolCallId: "1",
            toolName: "save",
            input: '{"password":"[SECRET 1]"}',
          },
        ],
        finishReason,
        usage,
        warnings: [],
      }),
    });
    const result = await generateText({
      model: withPrivateDataHidden(model),
      system: "Summarize.",
      messages: [
        { role: "user", content: `card ${CARD}` },
        {
          role: "assistant",
          content: [
            {
              type: "tool-call",
              toolCallId: "0",
              toolName: "read",
              input: { q: CARD },
            },
          ],
        },
        {
          role: "tool",
          content: [
            {
              type: "tool-result",
              toolCallId: "0",
              toolName: "read",
              output: { type: "json", value: { found: [PASSWORD] } },
            },
          ],
        },
      ],
    });

    const sent = JSON.stringify(model.doGenerateCalls[0].prompt);
    expect(sent).not.toContain(CARD);
    expect(sent).not.toContain(JSON.stringify(PASSWORD).slice(1, -1));
    expect(sent.match(/\[CARD 1\]/g)?.length).toBeGreaterThanOrEqual(2);
    expect(result.text).toBe(`Paid with ${CARD}.`);
    expect(result.toolCalls[0].input).toEqual({ password: PASSWORD });
  });

  it("puts back a label split across the pieces of a stream", async () => {
    const pieces = ["See ", "[CA", "RD", " 1", "] and [no", "te] [CARD 9] ["];
    const model = new MockLanguageModelV3({
      doStream: async () => ({
        stream: simulateReadableStream({
          chunks: [
            { type: "text-start", id: "t" },
            ...pieces.map((delta) => ({
              type: "text-delta" as const,
              id: "t",
              delta,
            })),
            { type: "text-end", id: "t" },
            { type: "finish", finishReason, usage },
          ],
        }),
      }),
    });
    const parts: string[] = [];
    const result = streamText({
      model: withPrivateDataHidden(model),
      prompt: `card ${CARD}`,
    });
    for await (const part of result.textStream) parts.push(part);
    expect(parts.join("")).toBe(`See ${CARD} and [note] [CARD 9] [`);
    expect(parts.some((part) => /\[CA?R?D?$/.test(part))).toBe(false);
  });

  it("sends nothing when private data can't be hidden", async () => {
    const model = new MockLanguageModelV3();
    const call = () =>
      generateText({
        model: withPrivateDataHidden(model),
        prompt: CARD,
        maxRetries: 0,
      });
    mocks.redact.mockRejectedValueOnce(new Error("gone"));
    await expect(call()).rejects.toThrow("nothing was sent");
    mocks.redact.mockResolvedValueOnce({ status: "error", error: "failed" });
    await expect(call()).rejects.toThrow("nothing was sent");
    mocks.values = { privacy_redact_kinds: "cards" };
    await expect(call()).rejects.toThrow("nothing was sent");
    expect(model.doGenerateCalls).toHaveLength(0);
  });
});
