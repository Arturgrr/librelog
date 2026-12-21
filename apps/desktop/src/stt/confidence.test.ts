import { describe, expect, it } from "vitest";

import { providerWordConfidence, wordConfidenceLevel } from "./confidence";

describe("word confidence", () => {
  it("drops placeholder scores providers send without a real one", () => {
    expect(providerWordConfidence(1)).toBeNull();
    expect(providerWordConfidence(0)).toBeNull();
    expect(providerWordConfidence(Number.NaN)).toBeNull();
    expect(providerWordConfidence("0.4")).toBeNull();
    expect(providerWordConfidence(0.4321)).toBe(0.43);
  });

  it("marks only the words the model doubted", () => {
    const word = (confidence: unknown) => ({
      metadata: { timing: { source: "provider_word" }, confidence },
    });
    expect(wordConfidenceLevel(word(0.3))).toBe("low");
    expect(wordConfidenceLevel(word(0.6))).toBe("unsure");
    expect(wordConfidenceLevel(word(0.9))).toBeNull();
    expect(wordConfidenceLevel(word(1))).toBeNull();
    expect(wordConfidenceLevel({ metadata: null })).toBeNull();
    expect(wordConfidenceLevel({})).toBeNull();
  });
});
