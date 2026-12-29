//! What `GET /v1/meeting/status` says of the recording.

use std::time::Duration;

use anlg_local_api::transcription_api::{
    MeetingLevels, MeetingPhase, MeetingStatus, MeetingTranscriptionProgress as Progress,
    MeetingTranscriptionState as State,
};
use gpui::{App, Context};

use super::Agents;
use crate::{
    recorder::{Phase, RecorderEvent, recorder},
    transcriber::{TranscriberEvent, transcriber},
};

/// The levels change many times a second, and a few are enough for who follows them.
const EVERY: Duration = Duration::from_millis(250);

/// What the recorder and the transcriber don't remember.
#[derive(Default)]
pub struct Meeting {
    waits: bool,
    last: Option<Last>,
}

struct Last {
    note: String,
    started: Option<String>,
    transcription: Option<State>,
    error: Option<String>,
}

impl Meeting {
    pub fn follow(cx: &mut Context<Agents>) -> Self {
        cx.observe(&recorder(cx), |this: &mut Agents, _, cx| {
            this.meeting_soon(cx)
        })
        .detach();
        cx.observe(&transcriber(cx), |this: &mut Agents, _, cx| {
            this.meeting_soon(cx);
        })
        .detach();
        cx.subscribe(&recorder(cx), |this: &mut Agents, _, event, _| {
            let (note, state) = match event {
                RecorderEvent::Recorded { note, .. } => (note, State::Pending),
                RecorderEvent::Transcribed { note, .. } => (note, State::Done),
                RecorderEvent::News(_) | RecorderEvent::Trouble(_) => return,
            };
            if let Some(last) = this.meeting.last_of(note) {
                last.transcription = Some(state);
            }
        })
        .detach();
        cx.subscribe(&transcriber(cx), |this: &mut Agents, _, event, _| {
            match event {
                TranscriberEvent::Done { note, .. } => {
                    if let Some(last) = this.meeting.last_of(note) {
                        last.transcription = Some(State::Done);
                    }
                }
                // Only of use when it is this one that ends without a transcript.
                TranscriberEvent::Failed(text) => {
                    if let Some(last) = &mut this.meeting.last {
                        last.error = Some(text.to_string());
                    }
                }
                TranscriberEvent::Fallback(_)
                | TranscriberEvent::Dictated { .. }
                | TranscriberEvent::OneVoice => {}
            }
        })
        .detach();
        Self::default()
    }

    fn last_of(&mut self, note: &str) -> Option<&mut Last> {
        self.last.as_mut().filter(|last| last.note == note)
    }

    fn look(&mut self, cx: &App) -> MeetingStatus {
        let recorder = recorder(cx).read(cx);
        let phase = match recorder.phase() {
            Phase::Idle => MeetingPhase::Inactive,
            Phase::Starting => MeetingPhase::Starting,
            Phase::Recording => MeetingPhase::Recording,
            Phase::Saving => MeetingPhase::Finalizing,
        };
        let note = recorder
            .note()
            .filter(|_| phase != MeetingPhase::Inactive)
            .map(str::to_owned);
        if let Some(note) = &note {
            if phase == MeetingPhase::Starting || self.last_of(note).is_none() {
                self.last = Some(Last {
                    note: note.clone(),
                    started: None,
                    transcription: None,
                    error: None,
                });
            }
            let elapsed = recorder.elapsed();
            if phase == MeetingPhase::Recording
                && let Some(last) = &mut self.last
                && last.started.is_none()
            {
                let started = chrono::Utc::now() - elapsed;
                let started = started.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                last.started = Some(started);
            }
        }
        let active = matches!(phase, MeetingPhase::Recording | MeetingPhase::Finalizing);
        let hears = phase == MeetingPhase::Recording && !recorder.paused();
        let (mic, speaker) = recorder.sides();
        let round = |level: f32| (f64::from(level) * 100.).round() / 100.;
        MeetingStatus {
            phase,
            started_at: note
                .as_ref()
                .and_then(|_| self.last.as_ref()?.started.clone()),
            session_id: note,
            seconds: if active {
                recorder.elapsed().as_secs() as u32
            } else {
                0
            },
            paused: active && recorder.paused(),
            muted: active && recorder.muted(),
            levels: if hears {
                MeetingLevels {
                    mic: round(mic),
                    speaker: round(speaker),
                }
            } else {
                MeetingLevels::default()
            },
            final_transcription: self.transcription(cx),
        }
    }

    fn transcription(&mut self, cx: &App) -> Option<Progress> {
        let last = self.last.as_mut()?;
        let transcriber = transcriber(cx).read(cx);
        let step = if transcriber.is_importing(&last.note) {
            "importing"
        } else {
            "transcribing"
        };
        let progress = transcriber.progress(&last.note);
        let state = match (progress, last.transcription?) {
            (Some(_), _) => State::Running,
            // It ended, and nothing said that there is a transcript.
            (None, State::Running) => State::Failed,
            (None, state) => state,
        };
        last.transcription = Some(state);
        Some(Progress {
            session_id: last.note.clone(),
            state,
            progress: match state {
                State::Done => 1.,
                _ => progress.unwrap_or_default().into(),
            },
            step: progress.map(|_| step.to_owned()),
            error: last.error.clone().filter(|_| state == State::Failed),
        })
    }
}

impl Agents {
    fn meeting_soon(&mut self, cx: &mut Context<Self>) {
        if self.meeting.waits {
            return;
        }
        self.meeting.waits = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EVERY).await;
            let _ = this.update(cx, |this, cx| {
                this.meeting.waits = false;
                let status = this.meeting.look(cx);
                this.servers.api.set_meeting(status);
            });
        })
        .detach();
    }
}
