/** "1:05", "1:02:03" or "75" (seconds, decimals allowed) in milliseconds. */
export function parseClock(text: string): number | null {
  const parts = text.trim().split(":");
  if (parts.length > 3 || parts.some((part) => !/^\d+(\.\d+)?$/.test(part))) {
    return null;
  }
  const seconds = parts.reduce((total, part) => total * 60 + Number(part), 0);
  return Math.round(seconds * 1000);
}

/** Milliseconds as "m:ss.s", or "h:mm:ss.s" past an hour. */
export function formatClock(ms: number): string {
  const tenths = Math.max(0, Math.round(ms / 100));
  const seconds = (tenths % 600) / 10;
  const minutes = Math.floor(tenths / 600) % 60;
  const hours = Math.floor(tenths / 36_000);
  const secondsText = seconds.toFixed(1).padStart(4, "0");
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, "0")}:${secondsText}`
    : `${minutes}:${secondsText}`;
}

/** The range to keep, or why it can't be kept. */
export function trimRange(
  startText: string,
  endText: string,
  durationMs: number,
):
  | { startMs: number; endMs: number }
  | { error: "invalid" | "empty" | "whole" } {
  const startMs = parseClock(startText);
  const endMs = parseClock(endText);
  if (startMs === null || endMs === null) return { error: "invalid" };
  const end = Math.min(endMs, durationMs);
  if (end <= startMs) return { error: "empty" };
  // Within a tenth of a second of the whole recording, there is nothing to cut.
  if (startMs < 100 && end > durationMs - 100) return { error: "whole" };
  return { startMs, endMs: end };
}
