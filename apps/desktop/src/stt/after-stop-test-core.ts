import type {
  AfterStopPlan,
  MeetingOutcome,
  MeetingProgress,
  RepairFailure,
  RepairFailureOutcome,
  RepairReason,
  StoppedMeeting,
} from "@anlg/plugin-transcription";

const PERMANENT =
  /authentication failed|invalid_token|unauthorized|corrupt or unsupported|unsupported (?:audio|data)|invalid audio|no speech|empty transcript|\b(?:400|401|403|404|413|415|422)\b|bad request|invalid api key/i;

export function planAfterStop(meeting: StoppedMeeting): AfterStopPlan {
  if (meeting.summary_pending) return { action: "enhance_only", reasons: [] };
  const reasons: RepairReason[] = [];
  if (!meeting.live_transcription_active)
    reasons.push("live_transcription_unavailable");
  if (meeting.needs_batch_repair) reasons.push("live_stream_incomplete");
  if (meeting.refine_speakers) reasons.push("settled_speaker_diarization");
  if (meeting.transcript_write_failed)
    reasons.push("transcript_persistence_failed");
  if (reasons.length > 0 && meeting.has_audio && meeting.can_run_batch)
    return { action: "batch_then_enhance", reasons };
  const liveComplete = reasons.every(
    (reason) => reason === "settled_speaker_diarization",
  );
  return { action: liveComplete ? "enhance_only" : "none", reasons };
}

export function afterRepairFailure(
  failure: RepairFailure,
): RepairFailureOutcome {
  if (failure.refining)
    return {
      type: "keep_live_transcript",
      warn: !failure.superseded && !failure.stopped,
    };
  if (failure.stopped) return { type: "cancelled" };
  return failure.result_unusable || PERMANENT.test(failure.error)
    ? { type: "give_up" }
    : { type: "retry" };
}

export function meetingOutcome(progress: MeetingProgress): MeetingOutcome {
  const pending = progress.summary_pending;
  const empty =
    !progress.recovered &&
    !progress.has_audio &&
    !(progress.chunked_audio && progress.needs_batch_repair) &&
    !progress.transcript_touched &&
    !progress.transcript_write_failed;
  const changed = progress.transcript_touched || progress.repaired;
  const hasTranscript = pending !== null || progress.had_transcript || changed;
  const summary =
    pending ??
    (progress.refresh_summary || (progress.had_transcript && changed)
      ? "regenerate"
      : progress.repaired
        ? "refresh"
        : "if_empty");
  return {
    transcript_complete:
      pending !== null ||
      progress.repaired ||
      progress.action === "enhance_only" ||
      empty,
    has_transcript: hasTranscript,
    summary: hasTranscript ? summary : null,
    recovery_complete:
      !progress.retain_audio ||
      progress.summary_scheduled ||
      (!progress.has_audio && !progress.transcript_write_failed),
    audio_processed:
      (progress.action !== "batch_then_enhance" || progress.repaired) &&
      !progress.transcript_write_failed,
  };
}

/** Stands in for `crates/meeting-runtime`, which tests here can't run. */
export const afterStopCommands = {
  planAfterStop: async (meeting: StoppedMeeting) => ({
    status: "ok" as const,
    data: planAfterStop(meeting),
  }),
  afterRepairFailure: async (failure: RepairFailure) => ({
    status: "ok" as const,
    data: afterRepairFailure(failure),
  }),
  meetingOutcome: async (progress: MeetingProgress) => ({
    status: "ok" as const,
    data: meetingOutcome(progress),
  }),
};
