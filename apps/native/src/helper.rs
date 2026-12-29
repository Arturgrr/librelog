//! Questions with one short answer, for the model that writes the summaries.

pub mod contact;
pub mod folders;
pub mod format;

use std::{pin::pin, sync::Arc, time::Duration};

use anlg_db_core::Db;
use anlg_llm_client::{Error, Event, Request};
use futures::StreamExt as _;
use gpui::App;
use serde::de::DeserializeOwned;

use crate::{
    models::{self, Here},
    store::{self, Keys, Store, TextModel},
    summarizer::{Failure, summarizer},
};

const LONGEST: usize = 64 * 1024;

/// What the model is asked, which it answers with a JSON object.
pub struct Brief {
    pub system: String,
    pub question: String,
    pub most_tokens: u32,
    pub within: Duration,
    /// How often it is asked again when it could not answer.
    pub again: u32,
}

#[derive(Clone)]
pub struct Helper {
    pub db: Arc<Db>,
    pub keys: Keys,
    pub here: Here,
}

impl Helper {
    pub fn of(cx: &App) -> Self {
        Self {
            db: cx.global::<Store>().db(),
            keys: summarizer(cx).read(cx).keys(),
            here: models::here(cx),
        }
    }

    pub async fn answer<T: DeserializeOwned>(&self, brief: &Brief) -> Result<T, Failure> {
        let writers = store::load_writers(&self.db, &self.keys)
            .await
            .map_err(Failure::Setup)?;
        let model = self.here.reach(&writers.model).await?;
        answer(&writers.http, &model, brief).await
    }
}

pub async fn answer<T: DeserializeOwned>(
    http: &reqwest::Client,
    model: &TextModel,
    brief: &Brief,
) -> Result<T, Failure> {
    let mut left = brief.again;
    loop {
        // A model that has to be read from the disk takes longer to begin.
        let within = brief.within * if model.slow_to_start { 4 } else { 1 };
        let failure = match tokio::time::timeout(within, read(http, model, brief)).await {
            Ok(Ok(answer)) => return Ok(answer),
            Ok(Err(failure)) => failure,
            Err(_) => Failure::Silent,
        };
        if left == 0 || !failure.may_pass() {
            return Err(failure);
        }
        left -= 1;
    }
}

async fn read<T: DeserializeOwned>(
    http: &reqwest::Client,
    model: &TextModel,
    brief: &Brief,
) -> Result<T, Failure> {
    let request = Request {
        system: brief.system.clone(),
        prompt: brief.question.clone(),
        max_tokens: Some(brief.most_tokens),
        ..Request::default()
    };
    let mut events = pin!(anlg_llm_client::ask(http, &model.model, request));
    let mut text = String::new();
    while let Some(event) = events.next().await {
        if let Event::Text(more) = event? {
            text.push_str(&more);
        }
        if text.len() > LONGEST {
            return Err(Failure::Endless);
        }
    }
    if text.trim().is_empty() {
        return Err(Error::Empty.into());
    }
    let object = text
        .find('{')
        .zip(text.rfind('}'))
        .and_then(|(from, to)| text.get(from..=to))
        .and_then(|object| serde_json::from_str(object).ok());
    object.ok_or_else(|| Failure::Other(anyhow::anyhow!("the answer is not what was asked for")))
}
