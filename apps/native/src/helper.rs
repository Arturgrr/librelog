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

/// What the model is asked.
pub struct Brief {
    pub system: String,
    pub question: String,
    /// None for what the model gives.
    pub most_tokens: Option<u32>,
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

    /// What it answers with a JSON object, which the question has to ask for.
    pub async fn answer<T: DeserializeOwned>(&self, brief: &Brief) -> Result<T, Failure> {
        let (http, model) = self.model().await?;
        answer(&http, &model, brief).await
    }

    /// What the model chosen for the recaps of the screen writes, and its name.
    pub async fn recap(&self, brief: &mut Brief) -> Result<(String, String), Failure> {
        let writer = store::load_recap_writer(&self.db, &self.keys)
            .await
            .map_err(Failure::Setup)?;
        let model = self.here.reach(&writer.model).await?;
        brief.most_tokens = model.answer_limit();
        let text = ask(&writer.http, &model, brief, |text| {
            Some(text.trim().to_owned())
        });
        let name = format!("{}/{}", model.model.provider, model.model.model);
        Ok((text.await?, name))
    }

    pub async fn text(&self, brief: &Brief) -> Result<String, Failure> {
        let (http, model) = self.model().await?;
        ask(&http, &model, brief, |text| Some(text.trim().to_owned())).await
    }

    async fn model(&self) -> Result<(reqwest::Client, TextModel), Failure> {
        let writers = store::load_writers(&self.db, &self.keys, None)
            .await
            .map_err(Failure::Setup)?;
        let model = self.here.reach(&writers.model).await?;
        Ok((writers.http, model))
    }
}

/// `text` when it is not longer than `most`, or else its start with `end` after
/// it, cut between words when there is a place for it near.
pub fn cut_at_word(text: &str, most: usize, end: &str) -> String {
    let Some((most, _)) = text.char_indices().nth(most) else {
        return text.to_owned();
    };
    let start = &text[..most];
    let word = start.rfind(' ').filter(|at| at * 10 > most * 6);
    format!("{}{end}", start[..word.unwrap_or(most)].trim())
}

pub async fn answer<T: DeserializeOwned>(
    http: &reqwest::Client,
    model: &TextModel,
    brief: &Brief,
) -> Result<T, Failure> {
    ask(http, model, brief, |text| {
        let object = text.get(text.find('{')?..=text.rfind('}')?)?;
        serde_json::from_str(object).ok()
    })
    .await
}

async fn ask<T>(
    http: &reqwest::Client,
    model: &TextModel,
    brief: &Brief,
    understand: impl Fn(&str) -> Option<T>,
) -> Result<T, Failure> {
    let mut left = brief.again;
    loop {
        // A model that has to be read from the disk takes longer to begin.
        let within = brief.within * if model.slow_to_start { 4 } else { 1 };
        let failure = match tokio::time::timeout(within, read(http, model, brief)).await {
            Ok(Ok(text)) => match understand(&text) {
                Some(answer) => return Ok(answer),
                None => Failure::Other(anyhow::anyhow!("the answer is not what was asked for")),
            },
            Ok(Err(failure)) => failure,
            Err(_) => Failure::Silent,
        };
        if left == 0 || !failure.may_pass() {
            return Err(failure);
        }
        left -= 1;
    }
}

async fn read(http: &reqwest::Client, model: &TextModel, brief: &Brief) -> Result<String, Failure> {
    let request = Request {
        system: brief.system.clone(),
        prompt: brief.question.clone(),
        max_tokens: brief.most_tokens,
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
    Ok(text)
}
