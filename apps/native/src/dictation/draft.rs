//! An edit by voice that waits in a window: what is said next, or typed there,
//! changes it further, and it goes over the selection once the person says so.

use std::sync::Arc;

use anlg_dictation_core::context::ContextExclusions;
use anlg_dictation_engine::{
    insertion::{InsertMode, field::DictationField},
    return_to_app::ReturnTarget,
};
use gpui::{Context, EventEmitter, SharedString};
use tokio_util::sync::{CancellationToken, DropGuard};

use super::{
    Trouble,
    desktop::Insertion,
    job::Desk,
    refine::{self, Moment},
};
use crate::{
    i18n::tr,
    store::{DictationWriters, Refining},
};

/// What a draft starts from.
pub struct Edit {
    pub draft: String,
    pub instruction: String,
    pub field: Option<Arc<DictationField>>,
    pub refining: Refining,
    pub writers: DictationWriters,
    pub exclusions: Option<ContextExclusions>,
    pub return_to: Option<ReturnTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Ready,
    Changing,
    Inserting,
}

/// The draft is where it should be, or given up.
pub struct Over;

pub struct Draft {
    pub original: String,
    pub text: String,
    pub instructions: Vec<SharedString>,
    pub status: Status,
    pub wrong: Option<SharedString>,
    edit: Arc<Edit>,
    desk: Arc<Desk>,
    runtime: tokio::runtime::Handle,
    changing: Option<DropGuard>,
}

impl EventEmitter<Over> for Draft {}

impl Draft {
    pub(super) fn new(desk: Arc<Desk>, runtime: tokio::runtime::Handle, edit: Edit) -> Self {
        let selection = edit.field.as_ref().and_then(|it| it.selection.clone());
        Self {
            original: selection.unwrap_or_default(),
            text: edit.draft.clone(),
            instructions: vec![edit.instruction.clone().into()],
            status: Status::Ready,
            wrong: None,
            edit: Arc::new(edit),
            desk,
            runtime,
            changing: None,
        }
    }

    /// Does one more change. It takes the place of one that is not done yet.
    pub fn change(&mut self, instruction: &str, cx: &mut Context<Self>) {
        let instruction = instruction.trim().to_owned();
        if instruction.is_empty() || self.status == Status::Inserting {
            return;
        }
        let stop = CancellationToken::new();
        self.changing = Some(stop.clone().drop_guard());
        self.status = Status::Changing;
        self.wrong = None;
        let (desk, edit) = (self.desk.clone(), self.edit.clone());
        let (draft, asked) = (self.text.clone(), instruction.clone());
        let work = self
            .runtime
            .spawn(async move { change(&desk, &edit, draft, asked, &stop).await });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                match done {
                    Ok(Err(Trouble::Stopped)) => return,
                    Ok(Ok(text)) => {
                        this.text = text;
                        this.instructions.push(instruction.into());
                    }
                    Ok(Err(trouble)) => this.wrong = Some(trouble.text()),
                    Err(_) => this.wrong = Some(tr("Could not apply this change.")),
                }
                this.status = Status::Ready;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Writes it over the selection that it came from. When that is not there any
    /// more nothing is typed, and the draft is copied.
    pub fn insert(&mut self, cx: &mut Context<Self>) {
        if self.status != Status::Ready || self.text.trim().is_empty() {
            return;
        }
        self.status = Status::Inserting;
        cx.notify();
        let (desk, edit, text) = (self.desk.clone(), self.edit.clone(), self.text.clone());
        let work = self.runtime.spawn(async move {
            let fingerprint = edit.field.as_ref().and_then(|it| it.fingerprint.clone());
            let done = desk
                .desktop
                .insert(Insertion {
                    text: text.clone(),
                    mode: fingerprint.map_or(InsertMode::Fit, |fingerprint| {
                        InsertMode::ReplaceSelection { fingerprint }
                    }),
                    exclusions: edit.exclusions.clone(),
                    send: None,
                    return_to: edit.return_to.clone(),
                })
                .await;
            if matches!(&done, Ok(done) if !done.no_field) {
                return true;
            }
            if let Err(error) = desk.desktop.copy(text).await {
                tracing::error!(%error, "a draft was not copied");
            }
            false
        });
        cx.spawn(async move |this, cx| {
            let inserted = work.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if inserted {
                    cx.emit(Over);
                    return;
                }
                this.status = Status::Ready;
                this.wrong = Some(tr(
                    "Could not write the draft over your selection, so it was copied instead. Paste it where you want it.",
                ));
                cx.notify();
            });
        })
        .detach();
    }

    pub fn give_up(&mut self, cx: &mut Context<Self>) {
        self.changing = None;
        cx.emit(Over);
    }
}

/// The draft as the instruction changes it, in the way that an edit by voice of
/// a selection with the draft in it does.
async fn change(
    desk: &Desk,
    edit: &Edit,
    draft: String,
    instruction: String,
    stop: &CancellationToken,
) -> Result<String, Trouble> {
    let of = edit.field.as_deref();
    let field = DictationField {
        context: of.and_then(|field| field.context.clone()),
        selection: Some(draft),
        fingerprint: of
            .and_then(|field| field.fingerprint.clone())
            .or_else(|| Some("draft".into())),
        ..Default::default()
    };
    let refined = refine::refine(
        &desk.here,
        &edit.writers,
        Refining {
            voice_edit: true,
            ..edit.refining.clone()
        },
        Moment {
            operation: uuid::Uuid::new_v4().to_string(),
            text: instruction,
            terms: Vec::new(),
            field: Some(&field),
            extra: None,
            prompt: None,
            before: None,
        },
        stop,
    )
    .await;
    match refined {
        Ok(refined) if refined.edit => Ok(refined.text),
        Err(Trouble::Stopped) => Err(Trouble::Stopped),
        _ => Err(Trouble::Said(tr(
            "Your AI model couldn't apply this change.",
        ))),
    }
}
