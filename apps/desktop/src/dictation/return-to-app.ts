import type { ReturnTarget } from "@anlg/plugin-dictation";

/**
 * The app a dictation's insertion brings back first: the one it started in,
 * only when another app was in front as its recording ended. A move made
 * after that, while it transcribes, is where the person wants the text.
 */
export function returnTarget(
  start: ReturnTarget | null,
  end: ReturnTarget | null,
): ReturnTarget | null {
  return start && end && start.pid !== end.pid ? start : null;
}
