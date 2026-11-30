import { expect, test } from "vitest";

import { browseSttEntries, NO_STT_FILTERS, type SttEntry } from "./browse";
import type { SttModelEntry } from "./catalog";
import { PROVIDERS } from "./shared";

function entry(providerId: string, models: Partial<SttModelEntry>[]): SttEntry {
  return {
    provider: PROVIDERS.find(({ id }) => id === providerId)!,
    status: {
      configured: true,
      setup: { kind: "ready" },
      models: [],
    },
    models: models.map((model) => ({
      id: "model",
      isDownloaded: true,
      isDeprecated: false,
      recommended: null,
      mode: "batch",
      ...model,
    })),
  };
}

test("Downloaded only lists the models on this computer, smallest first or by name", () => {
  const entries = [
    entry("gguf", [
      {
        id: "gguf-whisper-large-v3-turbo",
        displayName: "Whisper",
        sizeBytes: 900,
      },
      { id: "gguf-gigaam-v3", displayName: "GigaAM", sizeBytes: 300 },
      {
        id: "gguf-nemotron-3.5-asr",
        displayName: "Nemotron",
        isDownloaded: false,
      },
      { id: "gguf-qwen3-asr-0.6b", displayName: "Qwen3", sizeBytes: null },
    ]),
    entry("deepgram", [{ id: "nova-3-general" }]),
  ];
  const browse = (sort: "name" | "size") =>
    browseSttEntries(
      entries,
      "",
      { ...NO_STT_FILTERS, downloadedOnly: true, sort },
      () => undefined,
    ).map(({ provider, models }) => [provider.id, models.map(({ id }) => id)]);

  expect(browse("size")).toEqual([
    [
      "gguf",
      ["gguf-gigaam-v3", "gguf-whisper-large-v3-turbo", "gguf-qwen3-asr-0.6b"],
    ],
  ]);
  expect(browse("name")).toEqual([
    [
      "gguf",
      ["gguf-gigaam-v3", "gguf-qwen3-asr-0.6b", "gguf-whisper-large-v3-turbo"],
    ],
  ]);
});
