import { describe, expect, it } from "vitest";

import { dictionaryTermsRead, vocabularyUse } from "./vocabulary-use";

const terms = (count: number) =>
  Array.from({ length: count }, (_, index) => `Term${index}`);

describe("dictionaryTermsRead", () => {
  it("counts what each kind of model reads, within its limit and the Dictionary's strength", () => {
    const read = (
      provider: string,
      model: string,
      count: number,
      strength = "normal",
      replacements: string[] = [],
    ) =>
      dictionaryTermsRead({
        use: vocabularyUse(provider, model)!,
        terms: terms(count),
        replacements,
        strength,
      });

    expect(read("gguf", "gguf-parakeet-tdt-0.6b-v3", 10)).toBe(0);
    expect(read("soniqo", "soniqo-parakeet-streaming", 10)).toBe(0);
    expect(read("deepgram", "nova-3", 80)).toBe(50);
    expect(read("deepgram", "nova-3", 80, "normal", ["brb", "my email"])).toBe(
      48,
    );
    expect(read("deepgram", "nova-2", 80)).toBe(80);
    expect(read("assemblyai", "universal", 300)).toBe(100);
    expect(read("deepgram", "nova-3", 10, "off")).toBe(0);

    // Whisper's 192-token prompt holds fewer than 200 short names, and a
    // light strength half as many.
    const whisper = read("gguf", "gguf-whisper-large-v3-turbo", 200);
    expect(whisper).toBeGreaterThan(40);
    expect(whisper).toBeLessThan(100);
    expect(read("gguf", "gguf-whisper-large-v3-turbo", 200, "strong")).toBe(
      whisper,
    );
    const light = read("gguf", "gguf-whisper-large-v3-turbo", 200, "light");
    expect(Math.abs(light - whisper / 2)).toBeLessThanOrEqual(1);
  });

  it("knows nothing about a model it can't tell apart", () => {
    expect(vocabularyUse("custom", "anything")).toBeNull();
    expect(vocabularyUse("local_file", "local-file")).toBeNull();
    expect(vocabularyUse(undefined, undefined)).toBeNull();
  });
});
