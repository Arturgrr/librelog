import { expect, test } from "vitest";

import { foundryWhisperModels } from "./foundry-local";

test("keeps only the Whisper models Foundry Local lists", () => {
  expect(
    foundryWhisperModels({
      data: [
        { id: "openai-whisper-tiny-generic-cpu:1" },
        { id: "phi-4-mini-instruct-generic-gpu" },
        { id: "whisper-small" },
      ],
    }),
  ).toEqual(["openai-whisper-tiny-generic-cpu:1", "whisper-small"]);
  expect(foundryWhisperModels({ error: "nope" })).toEqual([]);
  expect(foundryWhisperModels(null)).toEqual([]);
});
