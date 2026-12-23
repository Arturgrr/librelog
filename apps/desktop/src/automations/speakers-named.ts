import { liveQueryClient } from "~/db";

// stt/queries calls this after every speaker assignment, and
// stt/session-speakers imports stt/queries, so it and the engine load lazily
// to keep the static import graph acyclic.
export function emitSpeakersNamedIfComplete(
  target: { sessionId: string } | { transcriptId: string },
): Promise<void> {
  return (async () => {
    const sessionId =
      "sessionId" in target
        ? target.sessionId
        : await findTranscriptSessionId(target.transcriptId);
    if (!sessionId || (await isCaptureInProgress(sessionId))) {
      return;
    }
    const { areAllSpeakersNamed, getSessionSpeakers } =
      await import("~/stt/session-speakers");
    if (!areAllSpeakersNamed(await getSessionSpeakers(sessionId))) {
      return;
    }
    const { runSpeakersNamedAutomations } = await import("./engine");
    await runSpeakersNamedAutomations(sessionId);
  })().catch((error) => {
    console.error("[automations] speakers.named check failed", error);
  });
}

// The transcript is still growing while a note is recorded or processed after
// the stop. The listener store only knows captures this window runs; the
// capture lifecycle marker covers captures run by another window.
async function isCaptureInProgress(sessionId: string): Promise<boolean> {
  const [{ listenerStore }, { loadCaptureLifecycleMarker }] = await Promise.all(
    [
      import("~/store/zustand/listener/instance"),
      import("~/stt/capture-lifecycle-storage"),
    ],
  );
  const state = listenerStore.getState();
  if (
    state.getSessionMode(sessionId) !== "inactive" ||
    state.live.postStopProcessingBySession[sessionId]
  ) {
    return true;
  }
  return (await loadCaptureLifecycleMarker(sessionId)) !== null;
}

async function findTranscriptSessionId(
  transcriptId: string,
): Promise<string | undefined> {
  const rows = await liveQueryClient.execute<{ session_id: string }>(
    `SELECT session_id FROM transcripts WHERE id = ? AND deleted_at IS NULL LIMIT 1`,
    [transcriptId],
  );
  return rows[0]?.session_id || undefined;
}
