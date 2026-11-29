type JumpListener = (request: { sessionId: string; ms: number }) => void;

const listeners = new Set<JumpListener>();

/** Scrolls the open transcript to a time on the session's timeline. */
export function jumpTranscriptTo(sessionId: string, ms: number) {
  for (const listener of listeners) listener({ sessionId, ms });
}

export function onTranscriptJump(listener: JumpListener) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
