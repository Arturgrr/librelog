//! Waits for the phrase that starts a dictation, and during one for the phrase
//! that ends it. It lets go of the microphone in a meeting and while the screen
//! is locked.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use anlg_dictation_core::WakePhrases;
use anlg_dictation_engine::wake::{WakeUpdate, listen};
use gpui::SharedString;

use super::{Message, job::Desk, words};
use crate::store::WakeWord;

const LOOK_AGAIN: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum WakeState {
    #[default]
    Off,
    /// Its model is not downloaded.
    NoModel,
    InMeeting,
    Locked,
    Starting,
    Listening,
    Failed(SharedString),
}

impl WakeState {
    /// It needs the microphone open.
    pub(super) fn listens(&self) -> bool {
        matches!(self, Self::Starting | Self::Listening)
    }
}

/// What keeps it from listening now.
async fn held_by(desk: &Desk) -> Option<WakeState> {
    if desk.meeting.load(Ordering::Relaxed) {
        Some(WakeState::InMeeting)
    } else if desk.desktop.locked().await {
        Some(WakeState::Locked)
    } else {
        None
    }
}

async fn until_held(desk: &Desk) -> WakeState {
    loop {
        tokio::time::sleep(LOOK_AGAIN).await;
        if let Some(state) = held_by(desk).await {
            return state;
        }
    }
}

pub async fn wait(desk: Arc<Desk>, wake: WakeWord) {
    let tell = |state| desk.tell(Message::Wakes(state));
    let phrases: &WakePhrases = &wake.phrases;
    loop {
        if let Some(state) = held_by(&desk).await {
            tell(state);
            tokio::time::sleep(LOOK_AGAIN).await;
            continue;
        }
        let languages = phrases.languages.clone();
        let recognize = match desk.here.listener(&wake.model, languages).await {
            Ok(Some(recognize)) => recognize,
            Ok(None) => {
                tell(WakeState::NoModel);
                tokio::time::sleep(LOOK_AGAIN).await;
                continue;
            }
            Err(error) => {
                tell(WakeState::Failed(words::in_language(&error)));
                return;
            }
        };
        tell(WakeState::Starting);
        let emit = |update| {
            desk.tell(match update {
                WakeUpdate::Listening => Message::Wakes(WakeState::Listening),
                WakeUpdate::Start => Message::Woke(true),
                WakeUpdate::Stop => Message::Woke(false),
                WakeUpdate::Failed { message } => {
                    Message::Wakes(WakeState::Failed(words::in_language(&message)))
                }
            });
            true
        };
        tokio::select! {
            ended = listen(&desk.recorder, recognize, phrases, &emit) => {
                if let Err(error) = ended {
                    tell(WakeState::Failed(words::in_language(&error)));
                }
                return;
            }
            state = until_held(&desk) => tell(state),
        }
    }
}
