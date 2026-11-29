import { describe, expect, test } from "vitest";

import type { SttModelEntry } from "./catalog";
import { compareModels } from "./model-benchmarks";

const entry = (id: string, languages: string[]): SttModelEntry => ({
  id,
  isDownloaded: false,
  isDeprecated: false,
  recommended: null,
  mode: "batch",
  languages,
});

const ranked = [
  entry("gguf-gigaam-v3", ["ru"]),
  entry("gguf-whisper-large-v3-turbo", ["*"]),
  entry("gguf-parakeet-tdt-0.6b-v3", ["en", "ru", "pt"]),
  entry("gguf-parakeet-ultra", ["en"]),
];

describe("compareModels", () => {
  test("puts the model in use first, then up to three that speak the language, and marks the lowest comparable error rate", () => {
    const { columns, records, bestErrors } = compareModels(
      ranked,
      ["ru"],
      "gguf-parakeet-tdt-0.6b-v3",
    );

    expect(columns.map(({ id }) => id)).toEqual([
      "gguf-parakeet-tdt-0.6b-v3",
      "gguf-gigaam-v3",
      "gguf-whisper-large-v3-turbo",
    ]);
    expect(records.map((record) => record?.value)).toEqual([6.52, 5.37, 5.36]);
    expect(bestErrors).toBe(2);
  });

  test("calls no model best when the figures come from different datasets", () => {
    const { columns, bestErrors } = compareModels(
      [ranked[3]!, ranked[2]!],
      ["en-US"],
      undefined,
    );

    expect(columns.map(({ id }) => id)).toEqual([
      "gguf-parakeet-ultra",
      "gguf-parakeet-tdt-0.6b-v3",
    ]);
    expect(bestErrors).toBeNull();
  });
});
