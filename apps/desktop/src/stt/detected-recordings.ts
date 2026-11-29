const MAX_DETECTED_RECORDING_SESSIONS = 256;

const detectedRecordingSessionIds = new Set<string>();

// Recordings started from a detected call (the meeting prompt or an app set
// to always record) end with their call. One started by hand asks first.
export function markRecordingStartedFromDetection(sessionId: string) {
  detectedRecordingSessionIds.delete(sessionId);
  detectedRecordingSessionIds.add(sessionId);
  while (detectedRecordingSessionIds.size > MAX_DETECTED_RECORDING_SESSIONS) {
    const oldest = detectedRecordingSessionIds.values().next().value;
    if (oldest === undefined) {
      break;
    }
    detectedRecordingSessionIds.delete(oldest);
  }
}

export function wasRecordingStartedFromDetection(sessionId: string) {
  return detectedRecordingSessionIds.has(sessionId);
}
