//! What happens to a meeting once its recording stopped: whether the transcript is written again
//! from the audio, what a failure of that means, and when the summary runs and the meeting is
//! done. Pure decisions: whoever holds the recording gathers the facts and carries them out.

mod failure;

pub use failure::{RepairFailure, RepairFailureOutcome, after_repair_failure};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SummaryMode {
    Regenerate,
    IfEmpty,
    Refresh,
}

/// What is known when the recording stopped and its live transcript was saved.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct StoppedMeeting {
    pub has_audio: bool,
    /// The live transcription was still running when the recording stopped.
    pub live_transcription_active: bool,
    /// The live text misses something the audio has.
    pub needs_batch_repair: bool,
    pub transcript_write_failed: bool,
    /// The recording is worth reading again to tell its speakers apart.
    pub refine_speakers: bool,
    /// The whole recording may be transcribed again.
    pub can_run_batch: bool,
    /// Only the summary was left when the app closed.
    pub summary_pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AfterStopAction {
    /// The transcript misses something and nothing can add it now.
    None,
    EnhanceOnly,
    BatchThenEnhance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RepairReason {
    LiveTranscriptionUnavailable,
    LiveStreamIncomplete,
    SettledSpeakerDiarization,
    TranscriptPersistenceFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct AfterStopPlan {
    pub action: AfterStopAction,
    pub reasons: Vec<RepairReason>,
}

pub fn plan_after_stop(meeting: &StoppedMeeting) -> AfterStopPlan {
    if meeting.summary_pending {
        return AfterStopPlan {
            action: AfterStopAction::EnhanceOnly,
            reasons: Vec::new(),
        };
    }
    let reasons: Vec<_> = [
        (
            !meeting.live_transcription_active,
            RepairReason::LiveTranscriptionUnavailable,
        ),
        (
            meeting.needs_batch_repair,
            RepairReason::LiveStreamIncomplete,
        ),
        (
            meeting.refine_speakers,
            RepairReason::SettledSpeakerDiarization,
        ),
        (
            meeting.transcript_write_failed,
            RepairReason::TranscriptPersistenceFailed,
        ),
    ]
    .into_iter()
    .filter_map(|(applies, reason)| applies.then_some(reason))
    .collect();
    let live_complete = reasons
        .iter()
        .all(|reason| *reason == RepairReason::SettledSpeakerDiarization);
    let action = if !reasons.is_empty() && meeting.has_audio && meeting.can_run_batch {
        AfterStopAction::BatchThenEnhance
    } else if live_complete {
        AfterStopAction::EnhanceOnly
    } else {
        AfterStopAction::None
    };
    AfterStopPlan { action, reasons }
}

/// What is known once the repair ended, or was not needed.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct MeetingProgress {
    pub action: AfterStopAction,
    /// The recording was transcribed again.
    pub repaired: bool,
    /// The summary that was left when the app closed.
    pub summary_pending: Option<SummaryMode>,
    /// This recording added text to the transcript.
    pub transcript_touched: bool,
    /// The note had a transcript before this recording.
    pub had_transcript: bool,
    pub transcript_write_failed: bool,
    pub has_audio: bool,
    pub retain_audio: bool,
    /// The app closed since the recording started.
    pub recovered: bool,
    pub chunked_audio: bool,
    pub needs_batch_repair: bool,
    /// A summary was made from a transcript that was still missing something.
    pub refresh_summary: bool,
    /// Nothing is left to do for the summary.
    pub summary_scheduled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct MeetingOutcome {
    /// The transcript has all there is, so the meeting can go on to its summary.
    pub transcript_complete: bool,
    /// There is text to summarize.
    pub has_transcript: bool,
    pub summary: Option<SummaryMode>,
    /// Nothing has to be tried again, so the recording's recovery state can go.
    pub recovery_complete: bool,
    /// The audio has given all its text, so the retention setting may delete it.
    pub audio_processed: bool,
}

pub fn meeting_outcome(progress: &MeetingProgress) -> MeetingOutcome {
    let summary_pending = progress.summary_pending.is_some();
    // A recording that caught nothing has nothing to wait for.
    let empty = !(progress.recovered
        || progress.has_audio
        || (progress.chunked_audio && progress.needs_batch_repair)
        || progress.transcript_touched
        || progress.transcript_write_failed);
    let has_transcript = summary_pending
        || progress.had_transcript
        || progress.transcript_touched
        || progress.repaired;
    let summary = has_transcript.then(|| {
        progress.summary_pending.unwrap_or(
            if progress.refresh_summary
                || (progress.had_transcript && (progress.transcript_touched || progress.repaired))
            {
                SummaryMode::Regenerate
            } else if progress.repaired {
                SummaryMode::Refresh
            } else {
                SummaryMode::IfEmpty
            },
        )
    });
    MeetingOutcome {
        transcript_complete: summary_pending
            || progress.repaired
            || progress.action == AfterStopAction::EnhanceOnly
            || empty,
        has_transcript,
        summary,
        recovery_complete: !progress.retain_audio
            || progress.summary_scheduled
            || (!progress.has_audio && !progress.transcript_write_failed),
        audio_processed: (progress.action != AfterStopAction::BatchThenEnhance
            || progress.repaired)
            && !progress.transcript_write_failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE_COMPLETE: StoppedMeeting = StoppedMeeting {
        has_audio: true,
        live_transcription_active: true,
        needs_batch_repair: false,
        transcript_write_failed: false,
        refine_speakers: false,
        can_run_batch: true,
        summary_pending: false,
    };

    #[test]
    fn plans_a_repair_only_when_the_live_text_misses_something_and_the_audio_can_add_it() {
        use AfterStopAction::*;
        use RepairReason::*;
        for (name, meeting, action, reasons) in [
            ("live text is complete", LIVE_COMPLETE, EnhanceOnly, vec![]),
            (
                "recorded without live text",
                StoppedMeeting {
                    live_transcription_active: false,
                    ..LIVE_COMPLETE
                },
                BatchThenEnhance,
                vec![LiveTranscriptionUnavailable],
            ),
            (
                "every reason at once",
                StoppedMeeting {
                    live_transcription_active: false,
                    needs_batch_repair: true,
                    transcript_write_failed: true,
                    ..LIVE_COMPLETE
                },
                BatchThenEnhance,
                vec![
                    LiveTranscriptionUnavailable,
                    LiveStreamIncomplete,
                    TranscriptPersistenceFailed,
                ],
            ),
            (
                "live text came back after a gap",
                StoppedMeeting {
                    needs_batch_repair: true,
                    ..LIVE_COMPLETE
                },
                BatchThenEnhance,
                vec![LiveStreamIncomplete],
            ),
            (
                "live text could not be saved",
                StoppedMeeting {
                    transcript_write_failed: true,
                    ..LIVE_COMPLETE
                },
                BatchThenEnhance,
                vec![TranscriptPersistenceFailed],
            ),
            (
                "speakers to tell apart",
                StoppedMeeting {
                    refine_speakers: true,
                    ..LIVE_COMPLETE
                },
                BatchThenEnhance,
                vec![SettledSpeakerDiarization],
            ),
            (
                "speakers to tell apart, but no way to",
                StoppedMeeting {
                    refine_speakers: true,
                    can_run_batch: false,
                    ..LIVE_COMPLETE
                },
                EnhanceOnly,
                vec![SettledSpeakerDiarization],
            ),
            (
                "no way to transcribe",
                StoppedMeeting {
                    live_transcription_active: false,
                    can_run_batch: false,
                    ..LIVE_COMPLETE
                },
                None,
                vec![LiveTranscriptionUnavailable],
            ),
            (
                "no audio",
                StoppedMeeting {
                    live_transcription_active: false,
                    has_audio: false,
                    ..LIVE_COMPLETE
                },
                None,
                vec![LiveTranscriptionUnavailable],
            ),
            (
                "only the summary was left",
                StoppedMeeting {
                    live_transcription_active: false,
                    summary_pending: true,
                    ..LIVE_COMPLETE
                },
                EnhanceOnly,
                vec![],
            ),
        ] {
            assert_eq!(
                plan_after_stop(&meeting),
                AfterStopPlan { action, reasons },
                "{name}"
            );
        }
    }

    const REPAIR_FAILED: MeetingProgress = MeetingProgress {
        action: AfterStopAction::None,
        repaired: false,
        summary_pending: None,
        transcript_touched: true,
        had_transcript: false,
        transcript_write_failed: true,
        has_audio: true,
        retain_audio: true,
        recovered: false,
        chunked_audio: true,
        needs_batch_repair: true,
        refresh_summary: false,
        summary_scheduled: true,
    };

    #[test]
    fn audio_that_still_holds_text_is_never_processed_nor_the_transcript_complete() {
        for progress in [
            REPAIR_FAILED,
            MeetingProgress {
                action: AfterStopAction::BatchThenEnhance,
                transcript_write_failed: false,
                ..REPAIR_FAILED
            },
        ] {
            let outcome = meeting_outcome(&progress);
            assert!(!outcome.transcript_complete);
            assert!(!outcome.audio_processed);
        }
    }

    #[test]
    fn a_summary_replaces_an_earlier_one_only_when_the_transcript_changed_under_it() {
        let done = MeetingProgress {
            action: AfterStopAction::EnhanceOnly,
            transcript_write_failed: false,
            needs_batch_repair: false,
            ..REPAIR_FAILED
        };
        for (progress, summary) in [
            (done, Some(SummaryMode::IfEmpty)),
            (
                MeetingProgress {
                    repaired: true,
                    ..done
                },
                Some(SummaryMode::Refresh),
            ),
            (
                MeetingProgress {
                    had_transcript: true,
                    ..done
                },
                Some(SummaryMode::Regenerate),
            ),
            (
                MeetingProgress {
                    had_transcript: true,
                    transcript_touched: false,
                    ..done
                },
                Some(SummaryMode::IfEmpty),
            ),
            (
                MeetingProgress {
                    refresh_summary: true,
                    ..done
                },
                Some(SummaryMode::Regenerate),
            ),
            (
                MeetingProgress {
                    summary_pending: Some(SummaryMode::Refresh),
                    ..done
                },
                Some(SummaryMode::Refresh),
            ),
            (
                MeetingProgress {
                    transcript_touched: false,
                    ..done
                },
                None,
            ),
        ] {
            let outcome = meeting_outcome(&progress);
            assert!(outcome.transcript_complete && outcome.recovery_complete);
            assert_eq!(outcome.summary, summary, "{progress:?}");
        }
    }

    #[test]
    fn a_kept_recording_waits_for_a_summary_that_could_not_be_scheduled() {
        let unscheduled = MeetingProgress {
            action: AfterStopAction::EnhanceOnly,
            transcript_write_failed: false,
            summary_scheduled: false,
            ..REPAIR_FAILED
        };
        assert!(!meeting_outcome(&unscheduled).recovery_complete);
        assert!(
            meeting_outcome(&MeetingProgress {
                retain_audio: false,
                ..unscheduled
            })
            .recovery_complete
        );
    }

    #[test]
    fn a_recording_that_caught_nothing_ends_without_a_summary() {
        let empty = MeetingProgress {
            transcript_touched: false,
            transcript_write_failed: false,
            has_audio: false,
            needs_batch_repair: false,
            ..REPAIR_FAILED
        };
        let outcome = meeting_outcome(&empty);
        assert!(outcome.transcript_complete);
        assert_eq!(outcome.summary, None);
        for waiting in [
            MeetingProgress {
                recovered: true,
                ..empty
            },
            MeetingProgress {
                needs_batch_repair: true,
                ..empty
            },
        ] {
            assert!(!meeting_outcome(&waiting).transcript_complete);
        }
    }
}
