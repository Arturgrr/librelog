type JumpListener = (request: { sessionId: string; ms: number }) => boolean;

const PENDING_JUMP_TTL_MS = 10_000;

const listeners = new Set<JumpListener>();
const pending = new Map<string, { ms: number; requestedAt: number }>();

/**
 * Scrolls the open transcript to a time on the session's timeline. When no
 * mounted transcript covers that time yet (the tab is still opening), the
 * request waits briefly for one.
 */
export function jumpTranscriptTo(sessionId: string, ms: number) {
  for (const listener of listeners) {
    if (listener({ sessionId, ms })) {
      pending.delete(sessionId);
      return;
    }
  }
  pending.set(sessionId, { ms, requestedAt: Date.now() });
}

export function onTranscriptJump(listener: JumpListener) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function takePendingTranscriptJump(
  sessionId: string,
  handle: (ms: number) => boolean,
) {
  const request = pending.get(sessionId);
  if (!request) return;
  if (Date.now() - request.requestedAt > PENDING_JUMP_TTL_MS) {
    pending.delete(sessionId);
    return;
  }
  if (handle(request.ms)) pending.delete(sessionId);
}
