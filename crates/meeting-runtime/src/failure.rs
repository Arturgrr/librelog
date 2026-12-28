use std::sync::LazyLock;

use regex::Regex;

/// A transcription of the stopped recording that did not give a transcript.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct RepairFailure {
    pub error: String,
    pub stopped: bool,
    /// The transcription ended, but its result can't be used, now or on another try.
    pub result_unusable: bool,
    /// It only told the speakers of a complete live transcript apart.
    pub refining: bool,
    /// It gave way to another recording.
    pub superseded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RepairFailureOutcome {
    /// The live transcript is complete and was not replaced, so the meeting ends with it.
    KeepLiveTranscript {
        warn: bool,
    },
    /// Stopped by the person: the recording stays and is not transcribed again by itself.
    Cancelled,
    /// Another try would fail the same way; the recording stays for the person to try.
    GiveUp,
    Retry,
}

static PERMANENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)authentication failed|invalid_token|unauthorized|corrupt or unsupported|unsupported (?:audio|data)|invalid audio|no speech|empty transcript|\b(?:400|401|403|404|413|415|422)\b|bad request|invalid api key",
    )
    .expect("valid pattern")
});

pub fn after_repair_failure(failure: &RepairFailure) -> RepairFailureOutcome {
    if failure.refining {
        RepairFailureOutcome::KeepLiveTranscript {
            warn: !failure.superseded && !failure.stopped,
        }
    } else if failure.stopped {
        RepairFailureOutcome::Cancelled
    } else if failure.result_unusable || PERMANENT.is_match(&failure.error) {
        RepairFailureOutcome::GiveUp
    } else {
        RepairFailureOutcome::Retry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(error: &str) -> RepairFailure {
        RepairFailure {
            error: error.to_string(),
            stopped: false,
            result_unusable: false,
            refining: false,
            superseded: false,
        }
    }

    #[test]
    fn only_failures_that_would_repeat_end_the_retries() {
        for error in [
            "Bad Request: failed to process audio: corrupt or unsupported data",
            "No speech detected",
            "Authentication failed: 401 Unauthorized",
        ] {
            assert_eq!(
                after_repair_failure(&failure(error)),
                RepairFailureOutcome::GiveUp,
                "{error}"
            );
        }
        for error in [
            "request timed out",
            "429 Too Many Requests",
            "503 Service Unavailable",
            "database is locked",
            "nova-3 is not available for batch transcription",
            "STT connection is not available",
        ] {
            assert_eq!(
                after_repair_failure(&failure(error)),
                RepairFailureOutcome::Retry,
                "{error}"
            );
        }
        assert_eq!(
            after_repair_failure(&RepairFailure {
                result_unusable: true,
                ..failure("database is locked")
            }),
            RepairFailureOutcome::GiveUp
        );
    }

    #[test]
    fn a_failed_refinement_keeps_the_live_transcript_and_warns_only_about_a_real_failure() {
        for (stopped, superseded, warn) in [
            (false, false, true),
            (true, false, false),
            (false, true, false),
        ] {
            assert_eq!(
                after_repair_failure(&RepairFailure {
                    refining: true,
                    stopped,
                    superseded,
                    ..failure("401")
                }),
                RepairFailureOutcome::KeepLiveTranscript { warn }
            );
        }
        assert_eq!(
            after_repair_failure(&RepairFailure {
                stopped: true,
                ..failure("Transcription stopped.")
            }),
            RepairFailureOutcome::Cancelled
        );
    }
}
