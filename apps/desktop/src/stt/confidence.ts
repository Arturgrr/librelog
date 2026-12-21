/**
 * How sure the transcription model was of a word, as the provider reported
 * it. Many providers send a placeholder instead (always 1, or always 0), so
 * only values strictly between 0 and 1 are kept: they are the ones that
 * actually tell words apart.
 */
export function providerWordConfidence(confidence: unknown): number | null {
  if (typeof confidence !== "number" || !Number.isFinite(confidence)) {
    return null;
  }
  if (confidence <= 0 || confidence >= 1) return null;
  return Math.round(confidence * 100) / 100;
}

export type ConfidenceLevel = "low" | "unsure";

// Below these, a word is worth a second look. Most models score clear speech
// above 0.85, so the bands stay quiet on a good recording.
const LOW_CONFIDENCE = 0.5;
const UNSURE_CONFIDENCE = 0.75;

export function wordConfidenceLevel(word: {
  metadata?: unknown;
}): ConfidenceLevel | null {
  const metadata = word.metadata;
  if (!metadata || typeof metadata !== "object" || Array.isArray(metadata)) {
    return null;
  }
  const confidence = providerWordConfidence(
    (metadata as Record<string, unknown>).confidence,
  );
  if (confidence === null) return null;
  if (confidence < LOW_CONFIDENCE) return "low";
  if (confidence < UNSURE_CONFIDENCE) return "unsure";
  return null;
}
