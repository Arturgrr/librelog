import type {
  MeetingStatus,
  MeetingTranscriptionProgress,
} from "@anlg/plugin-local-api";

import type { BatchState } from "~/store/zustand/listener/batch";
import type { GeneralState } from "~/store/zustand/listener/general-shared";

export type MeetingStatusSource = {
  live: Pick<
    GeneralState["live"],
    | "status"
    | "loading"
    | "sessionId"
    | "seconds"
    | "paused"
    | "muted"
    | "amplitude"
    | "batchTranscriptionPendingBySession"
  >;
  batch: BatchState["batch"];
};

// Levels move all the time; two decimals is as fine as a meter needs, and
// keeps a steady signal from counting as a change.
const roundLevel = (level: number) => Math.round(level * 100) / 100;

/**
 * Turns the listener's state into what the local API reports about the
 * meeting. It remembers what the listener forgets: when the recording
 * started, which meeting was recorded last, and that its final transcription
 * finished once the listener clears it.
 */
export function createMeetingStatusTracker(now: () => number = Date.now) {
  let started: { sessionId: string; at: number } | null = null;
  let lastSessionId: string | null = null;
  let lastTranscription: MeetingTranscriptionProgress | null = null;

  const transcription = (
    source: MeetingStatusSource,
    sessionId: string,
  ): MeetingTranscriptionProgress | null => {
    const entry = source.batch[sessionId];
    if (entry) {
      const failed = entry.error !== undefined && entry.error !== null;
      return {
        sessionId,
        state: failed ? "failed" : entry.isComplete ? "done" : "running",
        progress: entry.isComplete
          ? 1
          : Math.max(0, Math.min(1, entry.percentage)),
        step: entry.phase ?? null,
        error: entry.error ?? null,
      };
    }
    if (source.live.batchTranscriptionPendingBySession[sessionId]) {
      return {
        sessionId,
        state: "pending",
        progress: 0,
        step: null,
        error: null,
      };
    }
    // The listener drops a transcription once it is saved.
    if (
      lastTranscription?.sessionId === sessionId &&
      (lastTranscription.state === "running" ||
        lastTranscription.state === "done")
    ) {
      return { ...lastTranscription, state: "done", progress: 1, error: null };
    }
    return null;
  };

  return (source: MeetingStatusSource): MeetingStatus => {
    const { live } = source;
    const phase =
      live.status === "active"
        ? "recording"
        : live.status === "finalizing"
          ? "finalizing"
          : live.loading
            ? "starting"
            : "inactive";
    const sessionId = phase === "inactive" ? null : live.sessionId;

    if (sessionId) {
      lastSessionId = sessionId;
      if (started?.sessionId !== sessionId && phase === "recording") {
        // Joined mid-recording (the window reloaded): count back from what
        // has been recorded.
        started = { sessionId, at: now() - live.seconds * 1000 };
      }
    } else {
      started = null;
    }

    lastTranscription = lastSessionId
      ? transcription(source, lastSessionId)
      : null;

    const active = phase === "recording" || phase === "finalizing";
    return {
      phase,
      sessionId,
      startedAt:
        started && started.sessionId === sessionId
          ? new Date(started.at).toISOString()
          : null,
      seconds: active ? Math.max(0, Math.floor(live.seconds)) : 0,
      paused: active && live.paused,
      muted: active && live.muted,
      levels:
        phase === "recording" && !live.paused
          ? {
              mic: roundLevel(live.amplitude.mic),
              speaker: roundLevel(live.amplitude.speaker),
            }
          : { mic: 0, speaker: 0 },
      finalTranscription: lastTranscription,
    };
  };
}
