/** How fast one model transcribed the sample, on this computer. */
export type SpeedTestResult = {
  model: string;
  /** Seconds of audio transcribed per second of work. */
  speed: number;
};

// Live transcription needs more than real time: the meeting audio arrives as
// the model works, and other apps share the computer. Twice real time leaves
// that headroom.
export const LIVE_SPEED = 2;

// The shortest dictation worth timing: shorter, fixed per-run costs would
// swamp the transcription itself.
export const MIN_SAMPLE_MS = 3000;

export function transcriptionSpeed(audioMs: number, elapsedMs: number) {
  return elapsedMs > 0 ? audioMs / elapsedMs : 0;
}

/**
 * Suggests a model from the speed test: the first in `order` (best for the
 * languages first) that keeps up live, or else the fastest, to transcribe
 * after the recording instead.
 */
export function suggestFromSpeedTest(
  results: readonly SpeedTestResult[],
  order: readonly string[],
): { model: string; live: boolean } | null {
  const ranked = [...results].sort(
    (a, b) => rank(order, a.model) - rank(order, b.model),
  );
  const live = ranked.find((result) => result.speed >= LIVE_SPEED);
  if (live) return { model: live.model, live: true };

  const fastest = ranked.reduce<SpeedTestResult | null>(
    (best, result) => (!best || result.speed > best.speed ? result : best),
    null,
  );
  return fastest && fastest.speed > 0
    ? { model: fastest.model, live: false }
    : null;
}

function rank(order: readonly string[], model: string) {
  const index = order.indexOf(model);
  return index === -1 ? order.length : index;
}
