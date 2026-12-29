//! What a coding agent asks the person to show it. Asking never records: only the person
//! begins, and what they make next is the answer.

use std::{rc::Rc, time::Duration};

use anlg_local_api::transcription_api::{AnnotationRequest, AnnotationRequestState as State};
use gpui::{App, Context, SharedString};

use super::{Agents, agents};
use crate::{
    annotate::{Annotated, Refusal, Request, RequestState, annotate},
    i18n::{fill, tr},
    notices::{self, Answer, Notice},
};

const SHOWN_FOR: Duration = Duration::from_secs(60);

fn key(request: &str) -> String {
    format!("annotation-request:{request}")
}

/// Whose request it is, as the agent named itself.
pub fn asker(request: &Request) -> SharedString {
    match &request.from {
        Some(name) => fill(tr("{0} asks you to show something"), "0", name),
        None => tr("An AI agent asks you to show something"),
    }
}

pub(super) fn follow(cx: &mut Context<Agents>) {
    cx.subscribe(
        &annotate(cx),
        |this: &mut Agents, _, event, cx| match event {
            Annotated::Asked(request) => {
                this.asked = Some(request.clone());
                cx.notify();
                let request = request.clone();
                cx.defer(move |cx| notify(request, cx));
            }
            Annotated::NotAsked(request) => {
                this.asked.take_if(|asked| asked.id == *request);
                cx.notify();
                notices::withdraw(&key(request), cx);
            }
            Annotated::Reported { request, state } => {
                this.asked.take_if(|asked| asked.id == *request);
                cx.notify();
                this.report(request, told(state));
            }
            Annotated::Notice(_) | Annotated::Made { .. } => {}
        },
    )
    .detach();
}

pub(super) fn ask(request: AnnotationRequest, cx: &mut App) {
    let AnnotationRequest { id, message, from } = request;
    let request = Request { id, message, from };
    annotate(cx).update(cx, |annotate, cx| annotate.request(request, cx));
}

pub(super) fn end(cx: &mut App) {
    annotate(cx).update(cx, |annotate, cx| annotate.end_requests(cx));
}

fn notify(request: Request, cx: &mut App) {
    let id = request.id.clone();
    let notice = Notice {
        key: key(&id),
        title: asker(&request),
        message: request.message.into(),
        lasts: Some(SHOWN_FOR),
        action: tr("Record"),
        ends: false,
        footer: None,
        icon: None,
        answered: Rc::new(move |answer, cx| {
            let Some(agents) = agents(cx) else {
                return;
            };
            agents.update(cx, |agents, cx| match answer {
                Answer::Accepted | Answer::Opened => agents.show_it(cx),
                Answer::Dismissed => agents.decline(id.clone(), cx),
                Answer::TimedOut | Answer::Footer => {}
            });
        }),
    };
    notices::show(notice, cx);
}

fn told(state: &RequestState) -> State {
    match state {
        RequestState::Recording => State::Recording,
        RequestState::Preparing => State::Preparing,
        RequestState::Done { annotation } => State::Done {
            annotation_id: annotation.clone(),
        },
        RequestState::Declined => State::Declined,
        RequestState::Expired => State::Expired,
        RequestState::Failed { reason } => State::Failed {
            message: match reason {
                Refusal::Unavailable => "Show isn't available in this Librelog.".into(),
                Refusal::TurnedOff => {
                    "Show is turned off. It is in Librelog's Settings > Show.".into()
                }
                Refusal::PrivacyMode => "Show is paused while Privacy Mode is on.".into(),
                Refusal::RecordingAnother => {
                    "The person is recording another annotation right now.".into()
                }
                Refusal::ApiTurnedOff => "Librelog's local API was turned off.".into(),
                Refusal::Failed(failure) => failure.to_string(),
            },
        },
    }
}
