import { MockLanguageModelV3 } from "ai/test";
import { describe, expect, test } from "vitest";

import {
  acceptsAudio,
  audioDictationSystemPrompt,
  audioMediaType,
  transcribeWithAudioModel,
} from "./multimodal";

describe("acceptsAudio", () => {
  test.each([
    ["google_generative_ai", "gemini-3-flash", true],
    ["google_generative_ai", "models/gemini-2.5-pro", true],
    ["google_generative_ai", "gemini-3.5-transcribe", false],
    ["google_generative_ai", "gemini-embedding-001", false],
    ["openai", "gpt-audio-mini", true],
    ["openai", "gpt-4o-audio-preview", true],
    ["openai", "gpt-5", false],
    ["anthropic", "claude-opus-5-5", false],
  ])("%s %s → %s", (provider, model, expected) => {
    expect(acceptsAudio(provider, model)).toBe(expected);
  });
});

test("audioMediaType reads the recording's extension", () => {
  expect(audioMediaType("/tmp/a.WAV")).toBe("audio/wav");
  expect(audioMediaType("/tmp/a.mp3")).toBe("audio/mpeg");
  expect(audioMediaType("/tmp/a.xyz")).toBeNull();
});

test("the prompt names languages, terms and the person's instructions", () => {
  const prompt = audioDictationSystemPrompt({
    languages: ["pt", "en"],
    terms: ["Librelog", " "],
    instructions: "Use British spelling.",
  });
  expect(prompt).toContain("The speaker uses: pt, en.");
  expect(prompt).toContain("Spell these as written when heard: Librelog.");
  expect(prompt).toContain("Use British spelling.");
  expect(audioDictationSystemPrompt({ languages: [], terms: [] })).not.toMatch(
    /speaker uses|Spell these/,
  );
});

test("sends the recording as an audio file part and trims the reply", async () => {
  let prompt: unknown;
  const model = new MockLanguageModelV3({
    doGenerate: async (options) => {
      prompt = options.prompt;
      return {
        content: [{ type: "text", text: "  Hello, world.\n" }],
        finishReason: { unified: "stop", raw: "stop" },
        usage: {
          inputTokens: { total: 4, noCache: 4, cacheRead: 0, cacheWrite: 0 },
          outputTokens: { total: 2, text: 2, reasoning: 0 },
        },
        warnings: [],
      };
    },
  });

  const text = await transcribeWithAudioModel({
    model,
    path: "/tmp/dictation.wav",
    system: "system",
    signal: new AbortController().signal,
    deadlineMs: 1_000,
    readAudio: async () => new Uint8Array([1, 2, 3]),
  });

  expect(text).toBe("Hello, world.");
  expect(JSON.stringify(prompt)).toContain('"mediaType":"audio/wav"');
});

test("rejects an audio format it can't name", async () => {
  await expect(
    transcribeWithAudioModel({
      model: new MockLanguageModelV3(),
      path: "/tmp/dictation.raw",
      system: "",
      signal: new AbortController().signal,
      deadlineMs: 1_000,
      readAudio: async () => new Uint8Array(),
    }),
  ).rejects.toThrow("Unsupported audio file");
});
