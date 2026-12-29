//! Meetings from other apps and from files, read into
//! [`ImportedMeeting`]s that `agent-access` writes as notes.
//!
//! Only documented formats and APIs are read: Granola's public API,
//! Fireflies' GraphQL API, Otter's text and subtitle exports, Notion's ZIP
//! files, MacWhisper's and Whisper's JSON, and TXT, Markdown, Word, PDF, SubRip and WebVTT
//! files, alone, in folders or in ZIP files. [`local`] reads what other apps
//! keep on this computer.

#![forbid(unsafe_code)]

mod api;
mod csv;
mod document;
mod files;
mod fireflies;
mod granola;
mod local;
mod macwhisper;
mod subtitle;
mod text;
mod vocabulary;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub use anlg_agent_access::ImportedMeeting;
pub use csv::read_dictations_csv;
pub use files::{EXTENSIONS, ReadFiles, read_files};
pub use local::{
    ImportedDictation, LocalApp, ReadNotes, TextReplacement, read_apple_notes, read_dictations,
    read_text_replacements,
};
pub use vocabulary::{ImportedVocabulary, read_vocabulary};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The import was stopped.")]
    Cancelled,
    #[error("{0} did not accept the API key.")]
    Key(&'static str),
    #[error("{0} is limiting how much can be read right now. Try again later.")]
    Limit(&'static str),
    #[error("{service} could not be reached: {reason}")]
    Network {
        service: &'static str,
        reason: String,
    },
    #[error("{service} answered with an error: {reason}")]
    Service {
        service: &'static str,
        reason: String,
    },
    #[error("There is no text in this file. A scanned document needs its text recognized first.")]
    NoText,
    #[error("This file is too large.")]
    TooLarge,
    #[error("This kind of file can't be imported.")]
    Unsupported,
    #[error("This file is damaged: {0}")]
    Damaged(String),
    #[error("Nothing from {0} was found on this computer.")]
    NotFound(&'static str),
    #[error("This version of {0} keeps its history in a way Librelog can't read yet.")]
    Changed(&'static str),
    #[error(
        "Librelog isn't allowed to read Notes. Allow it in System Settings > Privacy & Security > Automation."
    )]
    NotesNotAllowed,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// An app whose meetings are read with the person's own API key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Service {
    Granola,
    Fireflies,
}

/// A meeting of a service, before it is read whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub source: &'static str,
    pub id: String,
    pub title: String,
    /// Unix milliseconds.
    pub started_at: Option<i64>,
}

impl Listed {
    /// The same as [`ImportedMeeting::key`] of the meeting it names.
    pub fn key(&self) -> String {
        format!("{}:{}", self.source, self.id)
    }
}

pub struct Client {
    api: api::Api,
    service: Service,
    granola_folders: tokio::sync::OnceCell<std::collections::HashMap<String, granola::Folder>>,
}

impl Client {
    pub fn new(service: Service, key: &str, stop: Stop) -> Result<Self> {
        let (name, base) = match service {
            Service::Granola => (granola::NAME, granola::BASE),
            Service::Fireflies => (fireflies::NAME, fireflies::BASE),
        };
        Self::at(service, name, base, key, stop)
    }

    fn at(service: Service, name: &'static str, base: &str, key: &str, stop: Stop) -> Result<Self> {
        Ok(Self {
            api: api::Api::new(name, base, key, stop)?,
            service,
            granola_folders: Default::default(),
        })
    }

    /// Every meeting the key can read, newest first. `found` hears how many
    /// there are so far.
    pub async fn list(&self, found: impl FnMut(usize)) -> Result<Vec<Listed>> {
        match self.service {
            Service::Granola => granola::list(&self.api, found).await,
            Service::Fireflies => fireflies::list(&self.api, found).await,
        }
    }

    pub async fn read(&self, id: &str) -> Result<ImportedMeeting> {
        match self.service {
            Service::Granola => {
                // A key that can't list folders still reads notes.
                let folders = self
                    .granola_folders
                    .get_or_init(async || granola::folders(&self.api).await.unwrap_or_default())
                    .await;
                granola::read(&self.api, folders, id).await
            }
            Service::Fireflies => fireflies::read(&self.api, id).await,
        }
    }
}

/// Stops an import that is running.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn check(&self) -> Result<()> {
        if self.0.load(Ordering::SeqCst) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// The language of a text long enough to tell, as its code.
fn language_of(text: &str) -> String {
    let sample: String = text.chars().take(4_000).collect();
    whatlang::detect(&sample)
        .filter(whatlang::Info::is_reliable)
        .map(|info| match info.lang() {
            whatlang::Lang::Por => "pt",
            whatlang::Lang::Eng => "en",
            whatlang::Lang::Spa => "es",
            whatlang::Lang::Fra => "fr",
            whatlang::Lang::Deu => "de",
            whatlang::Lang::Ita => "it",
            _ => "",
        })
        .unwrap_or_default()
        .to_owned()
}

fn spoken(meeting: &ImportedMeeting) -> String {
    let mut text = String::new();
    for turn in &meeting.turns {
        text.push_str(&turn.text);
        text.push('\n');
        if text.len() > 16_000 {
            break;
        }
    }
    text
}

/// Several names as a folder path. A slash in a name is not a folder.
fn folder_path<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names
        .into_iter()
        .map(|name| {
            name.split(['/', '\\'])
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("-")
        })
        .filter(|name| !name.is_empty() && name != "." && name != "..")
        .collect::<Vec<_>>()
        .join("/")
}

/// The place of `name` among the speakers, adding it when it is new.
fn speaker_index(
    speakers: &mut Vec<anlg_agent_access::ImportedSpeaker>,
    labels: &mut Vec<String>,
    label: &str,
    me: bool,
) -> usize {
    if let Some(index) = labels.iter().position(|known| known == label) {
        return index;
    }
    labels.push(label.to_owned());
    speakers.push(anlg_agent_access::ImportedSpeaker {
        name: if is_unnamed(label) {
            String::new()
        } else {
            label.to_owned()
        },
        me,
    });
    labels.len() - 1
}

/// Whether a label stands for a voice nobody named, in the languages the
/// exports come in.
fn is_unnamed(label: &str) -> bool {
    let label = label.trim().to_lowercase();
    let rest = [
        "unknown speaker",
        "speaker",
        "orador desconhecido",
        "orador",
        "falante",
        "palestrante",
        "participante",
        "hablante",
    ]
    .iter()
    .find_map(|word| label.strip_prefix(word));
    label.is_empty()
        || rest.is_some_and(|rest| {
            let rest = rest.trim();
            rest.chars().all(|c| c.is_ascii_digit()) || rest.chars().count() == 1
        })
}
