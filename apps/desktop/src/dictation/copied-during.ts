import { readText } from "@tauri-apps/plugin-clipboard-manager";

/** At most this many copies are added to one dictation. */
export const MAX_COPIED_ITEMS = 10;
/** And at most this much text from each. */
export const MAX_COPIED_CHARS = 5_000;
const POLL_MS = 400;

export type CopiedDuring = {
  /** Stops watching and gives what was copied, oldest first. */
  stop: () => string[];
};

/**
 * Watches the clipboard while a dictation records and keeps each new text
 * copied, so it can be added after the dictated words. What was already on
 * the clipboard when dictation started is never added.
 */
export function watchCopiedDuring(
  read: () => Promise<string> = readText,
  intervalMs = POLL_MS,
): CopiedDuring {
  const copied: string[] = [];
  let last: string | null = null;
  let started = false;
  let stopped = false;
  let reading = false;

  const poll = async () => {
    if (reading || stopped) return;
    reading = true;
    const text = await read().catch(() => null);
    reading = false;
    if (stopped || text === null) return;
    if (!started) {
      started = true;
      last = text;
      return;
    }
    if (text === last) return;
    last = text;
    const trimmed = text.trim();
    if (!trimmed || copied.includes(trimmed)) return;
    if (copied.length < MAX_COPIED_ITEMS)
      copied.push(trimmed.slice(0, MAX_COPIED_CHARS));
  };

  void poll();
  const timer = setInterval(() => void poll(), intervalMs);

  return {
    stop: () => {
      stopped = true;
      clearInterval(timer);
      return copied.slice();
    },
  };
}

/** The dictated text, then each copy on its own paragraph. */
export function withCopiedText(text: string, copied: string[]): string {
  if (copied.length === 0) return text;
  const head = text.trimEnd();
  return [head, ...copied].filter(Boolean).join("\n\n");
}
