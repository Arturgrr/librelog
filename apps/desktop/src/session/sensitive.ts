import { liveQueryClient } from "~/db";
import { isSessionAudioIdle } from "~/services/audio-retention";
import { deleteSessionAudio } from "~/session/attachments";
import { listenerStore } from "~/store/zustand/listener/instance";

/**
 * Deletes the session's audio once nothing records or transcribes it, so a
 * meeting marked sensitive while it records keeps its transcript but not
 * its recording.
 */
export function deleteSessionAudioWhenIdle(sessionId: string): Promise<void> {
  return new Promise((resolve, reject) => {
    let started = false;
    let unsubscribe: (() => void) | undefined;
    const attempt = () => {
      if (started || !isSessionAudioIdle(sessionId)) return;
      started = true;
      unsubscribe?.();
      deleteSessionAudio(sessionId, () => isSessionAudioIdle(sessionId)).then(
        () => resolve(),
        reject,
      );
    };
    attempt();
    if (!started) unsubscribe = listenerStore.subscribe(attempt);
  });
}

/** Sessions agents must not see: chat tools leave them out. */
export async function loadSensitiveSessionIds(): Promise<Set<string>> {
  const rows = await liveQueryClient.execute<{ id: string }>(
    "SELECT id FROM sessions WHERE sensitive <> 0 AND deleted_at IS NULL",
  );
  return new Set(rows.map((row) => row.id));
}
