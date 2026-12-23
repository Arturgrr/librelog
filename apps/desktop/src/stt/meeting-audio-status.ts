import { t } from "@lingui/core/macro";
import { create } from "zustand";

import { toast } from "@anlg/ui/components/ui/toast";

type MeetingAudioState = {
  /** The source picked for one meeting, overriding Settings until it stops. */
  choice: { sessionId: string; source: string } | null;
  /** The chosen source, while it can't be recorded and everything is. */
  missing: string | null;
};

export const useMeetingAudio = create<MeetingAudioState>(() => ({
  choice: null,
  missing: null,
}));

/** The source to record: what was picked for this meeting, else Settings'. */
export function resolveMeetingAudioSource(
  setting: string,
  choice: MeetingAudioState["choice"],
  recordingSessionId: string | null,
) {
  if (!choice) return setting;
  return !recordingSessionId || choice.sessionId === recordingSessionId
    ? choice.source
    : setting;
}

export function finishMeetingAudio(sessionId: string) {
  toast.dismiss(sourceToastId(sessionId));
  useMeetingAudio.setState(({ choice }) => ({
    choice: choice?.sessionId === sessionId ? null : choice,
    missing: null,
  }));
}

const sourceToastId = (sessionId: string) => `audio-source-${sessionId}`;
const MISSING = "audio_source_missing: ";

/**
 * Tells the person when the app or device they chose can't be recorded, and
 * everything the computer plays is recorded instead. True when `error` was
 * about the source.
 */
export function noteMeetingAudioSourceStatus(
  sessionId: string,
  error: string,
): boolean {
  if (error === "audio_source_ready") {
    useMeetingAudio.setState({ missing: null });
    toast.dismiss(sourceToastId(sessionId));
    return true;
  }
  if (!error.startsWith(MISSING)) return false;
  const missing = error.slice(MISSING.length);
  useMeetingAudio.setState({ missing });
  toast.warning(t`Recording all computer audio`, {
    id: sourceToastId(sessionId),
    duration: 10_000,
    description: missing.startsWith("device:")
      ? t`The output device you chose is not connected. Librelog goes back to it when it returns.`
      : t`The app you chose can't be heard. Librelog goes back to it when it plays again.`,
  });
  return true;
}
