import { describe, expect, test } from "vitest";

import {
  rankModelsForLanguages,
  recommendOnDeviceModel,
  transcribesOnCpu,
} from "./on-device-recommendation";

const GIB = 1024 * 1024 * 1024;
const models = [
  { id: "small", recommendedMemoryBytes: 8 * GIB },
  { id: "large", recommendedMemoryBytes: 16 * GIB },
];

describe("recommendOnDeviceModel", () => {
  test("chooses the most capable model that fits the available memory", () => {
    expect(recommendOnDeviceModel(models, 8 * GIB)).toBe("small");
    expect(recommendOnDeviceModel(models, 16 * GIB)).toBe("large");
    expect(recommendOnDeviceModel(models, 32 * GIB)).toBe("large");
  });

  test("uses the lightest model when memory is unknown or below the minimum", () => {
    expect(recommendOnDeviceModel(models)).toBe("small");
    expect(recommendOnDeviceModel(models, 4 * GIB)).toBe("small");
  });

  test("keeps source order when models have the same memory requirement", () => {
    expect(
      recommendOnDeviceModel(
        [
          { id: "first", recommendedMemoryBytes: 8 * GIB },
          { id: "second", recommendedMemoryBytes: 8 * GIB },
        ],
        16 * GIB,
      ),
    ).toBe("first");
  });

  test("returns null when the provider has no available models", () => {
    expect(recommendOnDeviceModel([], 16 * GIB)).toBeNull();
  });
});

describe("rankModelsForLanguages", () => {
  const EUROPEAN = ["en", "pt", "de", "es", "fr"];
  const catalog = [
    { id: "gguf-whisper-large-v3-turbo", languages: ["*"] },
    { id: "gguf-qwen3-asr-0.6b", languages: ["zh", "en", "pt", "ja"] },
    { id: "gguf-gigaam-v3", languages: ["ru"] },
    { id: "gguf-parakeet-tdt-0.6b-v3", languages: EUROPEAN },
  ];

  test("puts Parakeet v3, then Whisper turbo, first for Portuguese", () => {
    expect(rankModelsForLanguages(catalog, ["pt-BR"])).toEqual({
      recommended: "gguf-parakeet-tdt-0.6b-v3",
      order: [
        "gguf-parakeet-tdt-0.6b-v3",
        "gguf-whisper-large-v3-turbo",
        "gguf-qwen3-asr-0.6b",
        "gguf-gigaam-v3",
      ],
    });
  });

  test("skips a pick that does not cover every spoken language", () => {
    expect(rankModelsForLanguages(catalog, ["pt", "ja"]).recommended).toBe(
      "gguf-whisper-large-v3-turbo",
    );
  });
});

describe("rankModelsForLanguages on the CPU", () => {
  const catalog = [
    { id: "gguf-whisper-large-v3-turbo", languages: ["*"] },
    { id: "gguf-whisper-small", languages: ["*"] },
    { id: "gguf-cohere-transcribe", languages: ["en", "el", "vi"] },
    { id: "gguf-qwen3-asr-0.6b", languages: ["zh", "en", "vi"] },
    { id: "gguf-parakeet-tdt-0.6b-v3", languages: ["en", "pt"] },
  ];

  test("puts Whisper Small in place of the turbo", () => {
    expect(rankModelsForLanguages(catalog, ["ja"], { cpu: true })).toEqual({
      recommended: "gguf-whisper-small",
      order: [
        "gguf-whisper-small",
        "gguf-whisper-large-v3-turbo",
        "gguf-cohere-transcribe",
        "gguf-qwen3-asr-0.6b",
        "gguf-parakeet-tdt-0.6b-v3",
      ],
    });
  });

  test("drops the large models from the picks", () => {
    // Vietnamese picks Qwen3-ASR, Cohere, then the turbo.
    expect(
      rankModelsForLanguages(catalog, ["vi"], { cpu: true }).order.slice(0, 2),
    ).toEqual(["gguf-qwen3-asr-0.6b", "gguf-whisper-small"]);
    expect(
      rankModelsForLanguages(catalog, ["el"], { cpu: true }).recommended,
    ).toBe("gguf-whisper-small");
  });

  test("puts Cohere 2 Nano in place of the larger one", () => {
    const languages = ["ko", "el"];
    const cohere2 = [
      ...catalog,
      { id: "gguf-cohere-transcribe-2", languages },
      { id: "gguf-cohere-transcribe-2-nano", languages },
    ];
    expect(rankModelsForLanguages(cohere2, ["ko"]).recommended).toBe(
      "gguf-cohere-transcribe-2",
    );
    expect(
      rankModelsForLanguages(cohere2, ["ko"], { cpu: true }).recommended,
    ).toBe("gguf-cohere-transcribe-2-nano");
  });

  test("keeps the picks that are light already", () => {
    expect(
      rankModelsForLanguages(catalog, ["en"], { cpu: true }).recommended,
    ).toBe("gguf-parakeet-tdt-0.6b-v3");
  });
});

describe("transcribesOnCpu", () => {
  const gpu = { kind: "gpu" as const, failed: false };
  const failedGpu = { kind: "gpu" as const, failed: true };
  const cpu = { kind: "cpu" as const, failed: false };

  test("is true without a GPU, when chosen, or when Auto sets every GPU aside", () => {
    expect(transcribesOnCpu([cpu], "auto")).toBe(true);
    expect(transcribesOnCpu([gpu, cpu], "cpu")).toBe(true);
    expect(transcribesOnCpu([failedGpu, cpu], "auto")).toBe(true);
  });

  test("is false with a working GPU, a forced GPU, or unknown devices", () => {
    expect(transcribesOnCpu([gpu, cpu], "auto")).toBe(false);
    expect(transcribesOnCpu([failedGpu, cpu], "gpu")).toBe(false);
    expect(transcribesOnCpu(undefined, "auto")).toBe(false);
  });
});
