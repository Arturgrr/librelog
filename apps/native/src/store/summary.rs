use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anlg_db_app::SessionParticipantRow;
use anlg_db_core::Db;
use anlg_dictation_core::{FuzzySensitivity, VocabularyEntry, meeting::dictionary_text};
use anlg_language::Language;
use anlg_meeting_runtime::SummaryMode;
use anlg_note_summaries::{
    ACTION_ITEMS_PROMPT, Freshness, OpenItem, Owner, PendingSummary, SaveGeneratedSummaryRequest,
    SaveGeneratedTitleRequest, SessionDocumentUpdate, SummaryDocument, TitleCorrection,
    action_items_request, ensure_summary, freshness, has_summary_content, list_pending_summaries,
    list_summaries, main_summary, promise_summary, read_action_items, record_generation,
    replace_summary_template, save_action_items, save_generated_summary, save_generated_title,
    transcript_signature,
};
use anlg_summary::{
    ComposeGeneratedSummaryRequest, MemoHeadings, PrepareGeneratedSummaryRequest,
    PreparedGeneratedSummary, Sources, about_me, attach_sources, brief_system_prompt,
    collect_sources, compose_generated_summary, count_normalized_characters, detail_guidance,
    instruction, length_guidance, memo_sections, preferred_names, prepare_generated_summary,
    section_headings, strip_markers, summary_length_policy_for_texts,
};
use anlg_template_app::{
    EnhanceSystem, EnhanceTemplate, EnhanceUser, Participant, PreviousMeeting, Segment, Session,
    SummaryPart, Template as Prompt, TemplateSection, TitleSystem, TitleUser, Transcript, render,
};
use anyhow::Context as _;
use chrono::{DateTime, Local};
use serde_json::{Value, json};

use super::workflows::workflow_template;
use super::{
    EMPTY_NOTE, is_under,
    pictures::{Picture, pictures_in, pictures_in_text},
    settings::Settings,
    speech::{dictionary, spelling},
    transcript,
};
use crate::i18n::language;

const LEAST_WORDS: usize = 5;
const LEAST_CHARACTERS: usize = 160;
const MOST_OF_PREVIOUS: usize = 4_000;
const MOST_CHAT: i64 = 1_000;
const WITH_PICTURES: &str = "Attached note images are included as visual context. Use visible text, diagrams, screenshots, and other image content when it materially improves the summary.";
const UNTITLED: &str = "Untitled";
const SUMMARY: &str = "Summary";

/// How a summary was asked for.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    /// The summary that is written again, or else the one the note needs.
    pub page: Option<String>,
    /// The template it gets, or an empty one for none. When it is absent, the
    /// note says which.
    pub template: Option<String>,
    /// What the person wants different this time.
    pub instruction: String,
    /// The provider and the model for this time, instead of the chosen one.
    pub model: Option<(String, String)>,
    /// Writes a few sentences when little was said, which is refused otherwise.
    pub brief: bool,
    /// Nobody asked for it: a meeting ended.
    pub after_meeting: Option<SummaryMode>,
    /// It was promised before the app closed.
    pub promised: Option<PendingSummary>,
}

/// Why nothing is written.
#[derive(Debug, thiserror::Error)]
pub enum Refusal {
    #[error("there is no transcript")]
    NoTranscript,
    #[error("too little was said")]
    TooShort,
    #[error("there is a summary already")]
    AlreadyThere,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Everything a model needs to write a summary, and where it goes.
#[derive(Clone)]
pub struct Draft {
    pub note: String,
    pub document: SummaryDocument,
    pub promise: Option<PendingSummary>,
    pub system: String,
    pub first_section: Option<String>,
    /// The person chose a format of their own.
    pub free_format: bool,
    /// The template that the document gets with the new text, and its name.
    new_template: Option<(String, String)>,
    user: EnhanceUser,
    guidance: String,
    /// What the note shows, for a model that sees.
    pub pictures: Vec<Picture>,
    sources: Sources,
    signature: String,
    names: String,
    language: Option<String>,
    vocabulary: Vec<VocabularyEntry>,
    fuzzy: FuzzySensitivity,
}

impl Draft {
    pub fn transcripts(&self) -> &[Transcript] {
        &self.user.transcripts
    }

    /// The question that has the whole meeting, which `sees` its pictures.
    pub fn whole(&self, sees: bool) -> anyhow::Result<String> {
        self.finish(self.user.clone(), sees)
    }

    /// The question about a part of a long meeting.
    pub fn part(
        &self,
        transcripts: Vec<Transcript>,
        index: usize,
        total: usize,
    ) -> anyhow::Result<String> {
        ask(EnhanceUser {
            transcripts,
            ..self.bare(index, total)
        })
    }

    /// The question that makes one text of some parts.
    pub fn condense(
        &self,
        texts: Vec<String>,
        index: usize,
        total: usize,
    ) -> anyhow::Result<String> {
        ask(EnhanceUser {
            partial_summaries: texts,
            ..self.bare(index, total)
        })
    }

    /// The question that makes the summary out of its parts.
    pub fn combine(&self, texts: Vec<String>, sees: bool) -> anyhow::Result<String> {
        let user = EnhanceUser {
            transcripts: Vec::new(),
            partial_summaries: texts,
            ..self.user.clone()
        };
        self.finish(user, sees)
    }

    fn bare(&self, index: usize, total: usize) -> EnhanceUser {
        EnhanceUser {
            session: self.user.session.clone(),
            participants: self.user.participants.clone(),
            template: None,
            transcripts: Vec::new(),
            pre_meeting_memo: String::new(),
            post_meeting_memo: String::new(),
            previous_meeting: None,
            part: Some(SummaryPart {
                index: index as u32,
                total: total as u32,
            }),
            partial_summaries: Vec::new(),
        }
    }

    fn finish(&self, user: EnhanceUser, sees: bool) -> anyhow::Result<String> {
        let pictures = if sees { WITH_PICTURES } else { "" };
        Ok(sections([
            ask(user)?,
            pictures.into(),
            self.guidance.clone(),
        ]))
    }

    /// The model's text as it is kept, or nothing when there is none.
    pub fn read(&self, text: String) -> Option<PreparedGeneratedSummary> {
        let template = self.user.template.iter();
        let tag_sources = [&self.user.pre_meeting_memo, &self.user.post_meeting_memo]
            .into_iter()
            .chain(template.flat_map(|template| {
                let sections = template.sections.iter().flat_map(|section| {
                    std::iter::once(&section.title).chain(&section.description)
                });
                std::iter::once(&template.title)
                    .chain(&template.description)
                    .chain(sections)
            }))
            .cloned()
            .collect();
        prepare_generated_summary(PrepareGeneratedSummaryRequest { text, tag_sources })
    }

    /// What a title for the summary is asked for with: who writes it and the
    /// question.
    pub fn title(&self, summary: &PreparedGeneratedSummary) -> anyhow::Result<(String, String)> {
        let system = render(Prompt::TitleSystem(TitleSystem {
            language: self.language.clone(),
        }))?;
        let question = render(Prompt::TitleUser(TitleUser {
            enhanced_note: strip_markers(&summary.text_with_tags),
        }))?;
        Ok((sections([system, self.names.clone()]), question))
    }
}

/// The texts that say something, one below the other.
fn sections(texts: impl IntoIterator<Item = String>) -> String {
    let texts = texts.into_iter().filter(|text| !text.trim().is_empty());
    texts.collect::<Vec<_>>().join("\n\n")
}

fn ask(user: EnhanceUser) -> anyhow::Result<String> {
    Ok(render(Prompt::EnhanceUser(Box::new(user)))?)
}

/// The text of a summary as the person reads it while it is written.
pub fn answer_text(text: &str) -> String {
    strip_markers(text)
}

/// That text as a page.
pub fn text_page(text: &str) -> Arc<str> {
    let document = anlg_tiptap::md_to_tiptap_json(text);
    document.map_or_else(
        |_| EMPTY_NOTE.into(),
        |document| document.to_string().into(),
    )
}

/// The template that a summary was written with, or an empty one.
pub async fn summary_template(db: &Db, page: &str) -> anyhow::Result<String> {
    let template =
        sqlx::query_scalar("SELECT template_id FROM session_documents WHERE id = ?").bind(page);
    Ok(template
        .fetch_optional(db.pool())
        .await?
        .unwrap_or_default())
}

pub async fn auto_summary(db: &Db) -> anyhow::Result<bool> {
    Ok(Settings::load(db).await?.is_on("auto_summary"))
}

/// Whether a note has a summary with something in it.
pub async fn has_summary(db: &Db, note: &str) -> anyhow::Result<bool> {
    let title: String = sqlx::query_scalar("SELECT title FROM sessions WHERE id = ?")
        .bind(note)
        .fetch_optional(db.pool())
        .await?
        .unwrap_or_default();
    let mut connection = db.pool().acquire().await?;
    let summaries = list_summaries(&mut connection, note).await?;
    Ok(summaries
        .iter()
        .any(|summary| has_summary_content(&summary.body, &title)))
}

pub async fn list_promised(db: &Db) -> anyhow::Result<Vec<PendingSummary>> {
    Ok(list_pending_summaries(db.pool()).await?)
}

/// What was said in a note's meeting.
pub(super) struct Said {
    pub segments: Vec<Segment>,
    words: usize,
}

impl Said {
    pub async fn load(
        db: &Db,
        note: &str,
    ) -> anyhow::Result<(Self, Option<u64>, Option<u64>, String)> {
        let metadata: String = sqlx::query_scalar(
            "SELECT metadata_json FROM sessions WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(note)
        .fetch_optional(db.pool())
        .await?
        .context("the note is gone")?;
        let rows = anlg_db_app::list_session_transcripts(db.pool(), note).await?;
        let rendered = transcript::render(db, note, &metadata, &rows, language()).await?;
        let mut words = 0;
        let mut segments = Vec::new();
        for segment in rendered.segments.iter().filter(|it| !it.words.is_empty()) {
            words += segment.words.len();
            segments.push((
                segment.speaker_label.clone(),
                &segment.text,
                Some(segment.start_ms),
            ));
        }
        for turn in &rendered.plain {
            words += turn.text.split_whitespace().count();
            segments.push(("Speaker".into(), &turn.text, None));
        }
        let segments = segments
            .into_iter()
            .enumerate()
            .map(|(index, (speaker, text, start_ms))| Segment {
                id: Some(format!("s{}", index + 1)),
                speaker,
                text: text.clone(),
                start_ms,
            })
            .collect();
        let time = |time: Option<i64>| time.and_then(|time| u64::try_from(time).ok());
        let began = time(rows.iter().map(|row| row.started_at_ms).min());
        let ended = rows
            .iter()
            .map(|row| row.ended_at_ms.unwrap_or(row.started_at_ms));
        Ok((
            Self { segments, words },
            began,
            time(ended.max()),
            rows.first().map(|row| row.memo.clone()).unwrap_or_default(),
        ))
    }

    fn texts(&self) -> Vec<String> {
        self.segments.iter().map(|it| it.text.clone()).collect()
    }

    fn length(&self) -> Length {
        if self.words == 0 {
            Length::Nothing
        } else if self.words < LEAST_WORDS
            || count_normalized_characters(&self.texts().join(" ")) < LEAST_CHARACTERS
        {
            Length::Little
        } else {
            Length::Enough
        }
    }
}

/// How much was said, for a summary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Length {
    #[default]
    Nothing,
    Little,
    Enough,
}

/// What the summaries of a note are shown with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SummaryState {
    pub said: Length,
    /// A model was chosen to write with.
    pub has_model: bool,
    /// The one of this meeting's summaries, or an empty one for the settings'.
    pub language: String,
    /// The ones that say something.
    pub pages: HashMap<String, Freshness>,
}

pub async fn load_summary_states(db: &Db, note: &str) -> anyhow::Result<SummaryState> {
    let (said, ..) = Said::load(db, note).await?;
    let signature = transcript_signature(db.pool(), note).await?;
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT document.id, document.body, document.generation_metadata_json, session.title
         FROM session_documents AS document
         JOIN sessions AS session ON session.id = document.session_id
         WHERE session.id = ? AND document.kind IN ('summary', 'template_output')
           AND document.deleted_at IS NULL",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    let pages = rows
        .into_iter()
        .filter(|(_, body, _, title)| has_summary_content(body, title))
        .map(|(id, body, metadata, title)| {
            let document = serde_json::from_str(&body).unwrap_or_default();
            (id, freshness(&metadata, &document, &title, &signature))
        })
        .collect();
    let language: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(metadata_json, '$.summaryLanguage') FROM sessions
         WHERE id = ? AND deleted_at IS NULL AND json_valid(metadata_json)
           AND json_type(metadata_json, '$.summaryLanguage') = 'text'",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    Ok(SummaryState {
        said: said.length(),
        language: language.unwrap_or_default(),
        has_model: super::has_text_model(db).await?,
        pages,
    })
}

/// Keeps the language of a meeting's summaries, or none to follow the settings.
pub async fn set_summary_language(db: &Db, note: &str, language: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE sessions SET metadata_json = CASE
           WHEN NOT json_valid(metadata_json) THEN json_object('summaryLanguage', ?2)
           WHEN ?2 = '' THEN json_remove(metadata_json, '$.summaryLanguage')
           ELSE json_set(metadata_json, '$.summaryLanguage', ?2) END
         WHERE id = ?1 AND deleted_at IS NULL",
    )
    .bind(note)
    .bind(language)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Keeps a summary as it is, although its transcript changed or the fallback
/// model wrote it.
pub async fn keep_summary(db: &Db, page: &str) -> anyhow::Result<()> {
    anlg_note_summaries::accept_transcript_change(db.pool(), page).await?;
    anlg_note_summaries::dismiss_fallback_model(db.pool(), page).await?;
    Ok(())
}

/// What the person wrote in the note.
#[derive(Default)]
struct Memo {
    document: Value,
    markdown: String,
    template: String,
    updated_at: String,
    metadata: Value,
}

impl Memo {
    async fn load(db: &Db, note: &str) -> anyhow::Result<Self> {
        let row: Option<(String, String, String, String, String)> = sqlx::query_as(
            "SELECT body, body_format, template_id, updated_at, generation_metadata_json
             FROM session_documents
             WHERE session_id = ? AND kind = 'note' AND deleted_at IS NULL
             ORDER BY id <> session_id, created_at, id LIMIT 1",
        )
        .bind(note)
        .fetch_optional(db.pool())
        .await?;
        let Some((body, format, template, updated_at, metadata)) = row else {
            return Ok(Self::default());
        };
        let (document, markdown) = read_document(&body, &format);
        Ok(Self {
            document,
            markdown,
            template,
            updated_at,
            metadata: serde_json::from_str(&metadata).unwrap_or_default(),
        })
    }

    /// When its headings last changed, or else its text.
    fn headings_changed(&self, headings: &[String]) -> &str {
        let stored = &self.metadata["headings"];
        stored["updatedAt"]
            .as_str()
            .filter(|_| stored["key"] == headings.join("\n"))
            .unwrap_or(&self.updated_at)
    }

    /// The sections that the person made of the template in the note.
    fn sections(&self, template: Option<&Stored>) -> Vec<TemplateSection> {
        let headings = section_headings(&self.document);
        let applied = &self.metadata["appliedTemplate"];
        let applied: Option<Vec<String>> = applied["sections"]
            .as_array()
            .filter(|_| applied["templateId"] == self.template)
            .map(|sections| {
                sections
                    .iter()
                    .filter_map(|section| section.as_str().or(section["title"].as_str()))
                    .map(|title| title.trim().to_owned())
                    .filter(|title| !title.is_empty())
                    .collect()
            });
        let time = |text: &str| DateTime::parse_from_rfc3339(text).ok();
        let prefer_template = template.is_some_and(|template| {
            let written = time(self.headings_changed(&headings));
            written.is_some_and(|written| {
                time(&template.updated_at).is_some_and(|saved| saved > written)
            })
        });
        let known = template.map(|template| template.text.sections.as_slice());
        memo_sections(
            MemoHeadings {
                headings: &headings,
                applied: applied.as_deref(),
                prefer_template,
                template_missing: template.is_none(),
            },
            known.unwrap_or_default(),
        )
    }
}

pub(super) fn read_document(body: &str, format: &str) -> (Value, String) {
    if format == "markdown" {
        let document = anlg_tiptap::md_to_tiptap_json(body).unwrap_or_default();
        return (document, body.to_owned());
    }
    match serde_json::from_str(body) {
        Ok(document) => {
            let markdown = anlg_tiptap::tiptap_json_to_md(&document).unwrap_or_default();
            (document, markdown)
        }
        Err(_) => (Value::Null, body.to_owned()),
    }
}

/// A template as it is now.
struct Stored {
    text: EnhanceTemplate,
    updated_at: String,
}

impl Stored {
    async fn load(db: &Db, id: &str) -> anyhow::Result<Option<Self>> {
        if id.is_empty() {
            return Ok(None);
        }
        let templates = super::load_templates(db).await?.list;
        let Some(template) = templates.into_iter().find(|template| template.id == id) else {
            return Ok(None);
        };
        let updated_at = sqlx::query_scalar("SELECT updated_at FROM templates WHERE id = ?")
            .bind(id)
            .fetch_one(db.pool())
            .await?;
        let text = template.text;
        Ok(Some(Self {
            text: EnhanceTemplate {
                title: text.title,
                description: Some(text.description).filter(|it| !it.is_empty()),
                sections: text
                    .sections
                    .into_iter()
                    .map(|section| TemplateSection {
                        title: section.title,
                        description: Some(section.description),
                    })
                    .collect(),
            },
            updated_at,
        }))
    }
}

/// The template that a note's folders ask for: the one of its main folder or
/// the closest above it, or else the one filed in the most specific folder.
async fn folder_template(db: &Db, note: &str) -> anyhow::Result<Option<String>> {
    let folders: Vec<(String, bool)> = sqlx::query_as(
        "SELECT folder_path, 1 FROM sessions WHERE id = ?1 AND folder_path <> ''
         UNION ALL SELECT folder_path, 0 FROM session_extra_folders WHERE session_id = ?1",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    if folders.is_empty() {
        return Ok(None);
    }
    let main = folders.iter().find(|(_, main)| *main);
    if let Some((main, _)) = main {
        let given: Vec<(String, String)> = sqlx::query_as(
            "SELECT path, default_template_id FROM folders
             WHERE default_template_id <> ''",
        )
        .fetch_all(db.pool())
        .await?;
        let closest = given
            .into_iter()
            .filter(|(path, _)| is_under(main, path))
            .max_by_key(|(path, _)| path.len());
        if let Some((_, template)) = closest {
            return Ok(Some(template));
        }
    }
    let filed: Vec<(String, String)> = sqlx::query_as(
        "SELECT link.item_id, link.folder_path FROM item_folders AS link
         JOIN templates AS template ON template.id = link.item_id
         WHERE link.item_type = 'template'
         ORDER BY length(link.folder_path) DESC, link.folder_path, link.item_id",
    )
    .fetch_all(db.pool())
    .await?;
    Ok(filed
        .into_iter()
        .find(|(_, folder)| folders.iter().any(|(path, _)| is_under(path, folder)))
        .map(|(id, _)| id))
}

struct About {
    title: String,
    owner: String,
    source_apps: String,
    metadata: Value,
}

/// Gathers what the summary is made of. Nothing in the note changes but for the
/// place it is written to, and the promise of it after a meeting.
pub async fn prepare_summary(db: &Db, note: &str, wanted: &Ask) -> Result<Draft, Refusal> {
    // Read first: a transcript that changes meanwhile makes the summary old.
    let signature = transcript_signature(db.pool(), note)
        .await
        .context("name the transcript")?;
    let (said, started_at, ended_at, pre_meeting_memo) = Said::load(db, note).await?;
    let brief = match said.length() {
        Length::Nothing => return Err(Refusal::NoTranscript),
        Length::Little if !wanted.brief => return Err(Refusal::TooShort),
        length => length == Length::Little,
    };
    let settings = Settings::load(db).await?;
    let about = load_about(db, note).await?;
    let memo = Memo::load(db, note).await?;
    let place = Place::find(db, note, wanted, &about.title, &memo, &settings, brief).await?;
    let template_id = if brief { "" } else { place.template() };

    let stored = Stored::load(db, template_id).await?;
    let mut template = stored.as_ref().map(|stored| stored.text.clone());
    if !brief && template_id == memo.template {
        let sections = memo.sections(stored.as_ref());
        if !sections.is_empty() {
            template
                .get_or_insert_with(|| EnhanceTemplate {
                    title: "Meeting memo".into(),
                    description: None,
                    sections: Vec::new(),
                })
                .sections = sections;
        }
    }
    let format = if brief || !template_id.is_empty() {
        String::new()
    } else {
        settings.text("auto_summary_prompt")
    };
    let section_count = template.as_ref().map_or(0, |it| it.sections.len());
    let texts = said.texts();
    let language = summary_language(&settings, &about.metadata, &texts);

    let length = (!brief)
        .then(|| summary_length_policy_for_texts(&texts, section_count))
        .flatten()
        .and_then(|policy| length_guidance(&policy, !format.is_empty(), section_count > 0));
    let wish = instruction(&wanted.instruction);
    let guidance = sections([length.unwrap_or_default(), wish.clone()]);

    let dictionary = dictionary(&settings);
    let names = preferred_names(
        dictionary
            .iter()
            .map(|entry| (&*entry.term, &*entry.sounds_like)),
    );
    let system = if brief {
        brief_system_prompt(language.as_deref())
    } else {
        let system = EnhanceSystem {
            language: language.clone(),
            format_override: format.clone(),
        };
        let system = render(Prompt::EnhanceSystem(system)).context("write the question")?;
        format!(
            "{system}\n\n# Summary Mode\n\n{}",
            detail_guidance(section_count > 0)
        )
    };
    let about_me = about_me(
        &settings.text("profile_role"),
        &settings.text("profile_about_me"),
    );
    let system = sections([system, about_me, names.clone()]);

    let context = [
        memo.markdown.clone(),
        platforms(&about.source_apps),
        section("## Meeting chat", &chat_lines(db, note).await?),
        if settings.is_on("meeting_screen_descriptions_in_summary") {
            screens(db, note).await?
        } else {
            String::new()
        },
    ];
    let previous = if brief {
        None
    } else {
        Previous::load(db, note)
            .await?
            .map(|previous| previous.meeting)
    };
    let people = people(db, note, &about.owner).await?;
    let mut pictures = pictures_in_text(&pre_meeting_memo);
    pictures.extend(pictures_in(&memo.document));
    let user = EnhanceUser {
        session: Session {
            title: Some(about.title).filter(|title| !title.is_empty()),
            started_at: None,
            ended_at: None,
            event: None,
        },
        participants: people
            .into_iter()
            .map(|person| Participant {
                name: person.display_name,
                job_title: Some(person.job_title).filter(|it| !it.is_empty()),
                organization: Some(person.organization_name.trim().to_owned())
                    .filter(|it| !it.is_empty()),
            })
            .collect(),
        template,
        transcripts: vec![Transcript {
            segments: said.segments,
            started_at,
            ended_at,
            now_ms: None,
        }],
        pre_meeting_memo,
        post_meeting_memo: sections(context),
        previous_meeting: previous,
        part: None,
        partial_summaries: Vec::new(),
    };
    let (vocabulary, fuzzy) = spelling(&settings);
    let promise = match (&wanted.promised, wanted.after_meeting) {
        (Some(promised), _) => Some(promised.clone()),
        (None, Some(_)) => Some(
            promise_summary(db.pool(), note, &place.document)
                .await
                .context("promise the summary")?,
        ),
        (None, None) => None,
    };
    Ok(Draft {
        note: note.to_owned(),
        document: place.document,
        new_template: place.new_template,
        promise,
        system,
        // What was asked for this time may give the sections other names.
        first_section: user
            .template
            .as_ref()
            .filter(|_| wish.is_empty())
            .and_then(|template| Some(template.sections.first()?.title.clone())),
        free_format: brief || !format.is_empty(),
        sources: collect_sources(&user.transcripts, !user.post_meeting_memo.is_empty()),
        user,
        guidance,
        pictures,
        signature,
        names,
        language,
        vocabulary,
        fuzzy,
    })
}

/// Where a summary goes.
struct Place {
    document: SummaryDocument,
    new_template: Option<(String, String)>,
}

impl Place {
    fn template(&self) -> &str {
        match &self.new_template {
            Some((template, _)) => template,
            None => &self.document.template_id,
        }
    }

    async fn find(
        db: &Db,
        note: &str,
        wanted: &Ask,
        title: &str,
        memo: &Memo,
        settings: &Settings,
        brief: bool,
    ) -> Result<Self, Refusal> {
        let there = {
            let mut connection = db.pool().acquire().await.context("read the summaries")?;
            list_summaries(&mut connection, note)
                .await
                .context("read the summaries")?
        };
        let page = wanted
            .promised
            .as_ref()
            .map(|promised| &promised.note_id)
            .or(wanted.page.as_ref());
        if let Some(page) = page {
            let document = there
                .into_iter()
                .find(|document| document.id == *page)
                .context("the summary is gone")?;
            let new_template = match &wanted.template {
                Some(id) if *id != document.template_id => {
                    Some((id.clone(), template_title(db, id).await?))
                }
                _ => None,
            };
            return Ok(Self {
                document,
                new_template,
            });
        }

        let template = match &wanted.template {
            Some(template) => template.clone(),
            None if !memo.template.is_empty() => memo.template.clone(),
            None => {
                let mut found = workflow_template(db, settings, note).await?;
                if found.is_none() {
                    found = folder_template(db, note).await?;
                }
                found.unwrap_or_else(|| settings.text("selected_template_id"))
            }
        };
        let main = (brief || wanted.after_meeting.is_some())
            .then(|| main_summary(&there, title, &template))
            .flatten();
        if let Some(main) = main {
            if wanted.after_meeting == Some(SummaryMode::IfEmpty)
                && has_summary_content(&main.body, title)
            {
                return Err(Refusal::AlreadyThere);
            }
            return Ok(Self {
                document: main.clone(),
                new_template: None,
            });
        }
        let name = template_title(db, &template).await?;
        let document = ensure_summary(db.pool(), note, &template, &name)
            .await
            .context("make the summary")?;
        Ok(Self {
            document,
            new_template: None,
        })
    }
}

async fn template_title(db: &Db, id: &str) -> anyhow::Result<String> {
    let title: Option<String> = sqlx::query_scalar("SELECT title FROM templates WHERE id = ?")
        .bind(id)
        .fetch_optional(db.pool())
        .await?;
    Ok(title
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| SUMMARY.into()))
}

async fn load_about(db: &Db, note: &str) -> anyhow::Result<About> {
    let (title, owner, source_apps, metadata): (String, String, String, String) = sqlx::query_as(
        "SELECT title, owner_user_id, source_apps_json, metadata_json FROM sessions
         WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?
    .context("the note is gone")?;
    Ok(About {
        title,
        owner,
        source_apps,
        metadata: serde_json::from_str(&metadata).unwrap_or_default(),
    })
}

/// The language chosen for the meeting, or else the main one, unless most of it
/// was said in another that the person speaks. None leaves it to the model.
fn summary_language(settings: &Settings, metadata: &Value, texts: &[String]) -> Option<String> {
    if let Some(chosen) = metadata["summaryLanguage"]
        .as_str()
        .filter(|it| !it.is_empty())
    {
        return Some(chosen.to_owned());
    }
    let main = Some(settings.text("ai_language")).filter(|main| !main.is_empty())?;
    if settings.is_on("summary_use_main_language") {
        return Some(main);
    }
    let spoken = settings.list("spoken_languages");
    let codes: Vec<&str> = std::iter::once(&*main)
        .chain(spoken.iter().filter_map(Value::as_str))
        .collect();
    let known: Vec<(&str, Language)> = codes
        .into_iter()
        .filter_map(|code| Some((code, code.parse().ok()?)))
        .collect();
    let candidates: Vec<_> = known
        .iter()
        .map(|(_, language)| language.iso639())
        .collect();
    let dominant = anlg_language::dominant_language(texts.iter().map(String::as_str), &candidates);
    let at = candidates.iter().position(|it| Some(*it) == dominant);
    Some(at.map_or(main.clone(), |at| known[at].0.to_owned()))
}

/// Who else was in the meeting, without the entries that are the person too.
pub(super) async fn people(
    db: &Db,
    note: &str,
    owner: &str,
) -> anyhow::Result<Vec<SessionParticipantRow>> {
    let own: Option<(String, String)> =
        sqlx::query_as("SELECT email, metadata_json FROM humans WHERE id = ?")
            .bind(owner)
            .fetch_optional(db.pool())
            .await?;
    let mut emails = HashSet::new();
    if let Some((email, metadata)) = own {
        let metadata: Value = serde_json::from_str(&metadata).unwrap_or_default();
        let more = metadata["additionalEmails"]
            .as_array()
            .into_iter()
            .flatten();
        emails.extend(more.filter_map(Value::as_str).map(str::to_lowercase));
        emails.insert(email.to_lowercase());
        emails.remove("");
    }
    let mut people = anlg_db_app::list_session_participants(db.pool(), note).await?;
    people.retain(|person| {
        !person.human_id.is_empty()
            && person.human_id != owner
            && !person.display_name.trim().is_empty()
            && !emails.contains(&person.email.to_lowercase())
    });
    people.sort_by_cached_key(|person| (person.display_name.to_lowercase(), person.id.clone()));
    Ok(people)
}

fn platforms(source_apps: &str) -> String {
    let apps: Vec<Value> = serde_json::from_str(source_apps).unwrap_or_default();
    let mut seen = HashSet::new();
    let names: Vec<&str> = apps
        .iter()
        .filter_map(|app| app["platform"].as_str())
        .map(str::trim)
        .filter(|name| !name.is_empty() && seen.insert(*name))
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!("Meeting platform: {}", names.join(", "))
    }
}

/// What people wrote to each other while the meeting went on.
/// What was written in the chat of the meeting, a line for each message.
pub(super) async fn chat_lines(db: &Db, note: &str) -> anyhow::Result<Vec<String>> {
    let messages: Vec<String> = sqlx::query_scalar(
        "SELECT body FROM (
           SELECT id, body, created_at, sort_order FROM session_documents
           WHERE session_id = ? AND kind = 'meeting_chat' AND deleted_at IS NULL
           ORDER BY sort_order DESC, created_at DESC, id DESC LIMIT ?)
         ORDER BY sort_order, created_at, id",
    )
    .bind(note)
    .bind(MOST_CHAT)
    .fetch_all(db.pool())
    .await?;
    Ok(messages
        .iter()
        .filter_map(|message| {
            let message: Value = serde_json::from_str(message).ok()?;
            let platform = match message["platform"].as_str()? {
                "zoom" => "Zoom",
                "googleMeet" => "Google Meet",
                "microsoftTeams" => "Microsoft Teams",
                "slack" => "Slack",
                "discord" => "Discord",
                "webex" => "Webex",
                _ => "Meeting app",
            };
            let direction = match message["direction"].as_str() {
                Some("outgoing") => Some("sent"),
                Some("incoming") => Some("received"),
                _ => None,
            };
            let about: Vec<&str> = [
                Some(platform),
                message["timestamp"].as_str(),
                message["sender"].as_str(),
                direction,
            ]
            .into_iter()
            .flatten()
            .filter(|it| !it.is_empty())
            .collect();
            let text = message["text"].as_str()?.replace('\n', "\n  ");
            Some(format!("- {}\n  {text}", about.join(" · ")))
        })
        .collect())
}

/// What a model saw in the screens that were shared.
async fn screens(db: &Db, note: &str) -> anyhow::Result<String> {
    let screens: Vec<String> = sqlx::query_scalar(
        "SELECT body FROM session_documents
         WHERE session_id = ? AND kind = 'meeting_screen' AND deleted_at IS NULL
         ORDER BY sort_order, created_at",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    let lines: Vec<String> = screens
        .iter()
        .filter_map(|screen| {
            let screen: Value = serde_json::from_str(screen).ok()?;
            let seen = screen["description"]["text"].as_str()?;
            let seen = seen.split_whitespace().collect::<Vec<_>>().join(" ");
            let time = DateTime::parse_from_rfc3339(screen["capturedAt"].as_str()?).ok()?;
            let time = time.with_timezone(&Local).format("%H:%M");
            (!seen.is_empty()).then(|| format!("- {time}: {seen}"))
        })
        .collect();
    Ok(section(
        "## Shared screens, as described by a model",
        &lines,
    ))
}

fn section(heading: &str, lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("{heading}\n{}", lines.join("\n"))
    }
}

/// The meeting that this one goes on from.
struct Previous {
    meeting: PreviousMeeting,
    open: Vec<OpenItem>,
}

impl Previous {
    /// A sensitive meeting stays out of one that is not.
    async fn load(db: &Db, note: &str) -> anyhow::Result<Option<Self>> {
        let found: Option<(String, String, String)> = sqlx::query_as(
            "SELECT previous.id, previous.title,
               COALESCE(NULLIF(previous.started_at, ''), previous.created_at)
             FROM sessions AS current
             JOIN sessions AS previous
               ON previous.id = current.follow_up_of AND previous.deleted_at IS NULL
             WHERE current.id = ? AND current.deleted_at IS NULL
               AND (previous.sensitive = 0 OR current.sensitive <> 0)",
        )
        .bind(note)
        .fetch_optional(db.pool())
        .await?;
        let Some((id, title, date)) = found else {
            return Ok(None);
        };
        let texts: Vec<(String, String)> = sqlx::query_as(
            "SELECT body, body_format FROM session_documents
             WHERE session_id = ? AND kind IN ('summary', 'template_output', 'note')
               AND deleted_at IS NULL
             ORDER BY kind = 'note', sort_order, id",
        )
        .bind(&id)
        .fetch_all(db.pool())
        .await?;
        let summary = texts
            .iter()
            .map(|(body, format)| read_document(body, format).1.trim().to_owned())
            .find(|text| !text.is_empty())
            .unwrap_or_default();
        let mut summary = strip_markers(&summary);
        if let Some((end, _)) = summary.char_indices().nth(MOST_OF_PREVIOUS) {
            summary = format!("{}…", summary[..end].trim_end());
        }
        let open: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT item.id, item.text, item.due_at,
               COALESCE(NULLIF(human.name, ''), item.assignee_name)
             FROM action_items AS item
             LEFT JOIN humans AS human
               ON human.id = item.assignee_human_id AND human.deleted_at IS NULL
             WHERE item.session_id = ? AND item.source_type = 'meeting_summary'
               AND item.status <> 'done' AND item.deleted_at IS NULL
             ORDER BY item.source_order, item.id",
        )
        .bind(&id)
        .fetch_all(db.pool())
        .await?;
        let open: Vec<OpenItem> = open
            .into_iter()
            .enumerate()
            .map(|(index, (id, mut text, due, owner))| {
                if !owner.is_empty() {
                    text = format!("{owner}: {text}");
                }
                if !due.is_empty() {
                    text = format!("{text} (due {due})");
                }
                OpenItem {
                    label: format!("p{}", index + 1),
                    id,
                    text,
                }
            })
            .collect();
        let title = match title.trim() {
            "" => UNTITLED,
            title => title,
        };
        Ok(Some(Self {
            meeting: PreviousMeeting {
                title: title.to_owned(),
                date: date.get(..10).map(str::to_owned),
                summary,
                open_action_items: open.iter().map(|item| item.text.clone()).collect(),
            },
            open,
        }))
    }
}

/// Whether the note still waits for a title.
pub async fn is_untitled(db: &Db, note: &str) -> anyhow::Result<bool> {
    Ok(title_of(db, note).await?.trim().is_empty())
}

pub async fn title_of(db: &Db, note: &str) -> anyhow::Result<String> {
    Ok(load_about(db, note).await?.title)
}

/// Renames a note together with the first line of the summaries that start with
/// its title. Says no when there is none, and then nothing changed.
pub(super) async fn rename_with_headings(db: &Db, note: &str, title: &str) -> anyhow::Result<bool> {
    let current: Option<String> =
        sqlx::query_scalar("SELECT title FROM sessions WHERE id = ? AND deleted_at IS NULL")
            .bind(note)
            .fetch_optional(db.pool())
            .await?;
    let Some(current) = current else {
        return Ok(false);
    };
    // One that is owed is only written over the text it was promised for.
    let owed = list_pending_summaries(db.pool()).await?;
    let summaries: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, body, body_format FROM session_documents
         WHERE session_id = ? AND kind IN ('summary', 'template_output')
           AND deleted_at IS NULL AND trim(body) <> ''",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    let documents: Vec<_> = summaries
        .into_iter()
        .filter(|(id, body, _)| !owed.iter().any(|it| it.note_id == *id && it.body == *body))
        .filter_map(|(id, body, format)| {
            let (mut document, _) = read_document(&body, &format);
            retitle(&mut document, &current, title).then(|| SessionDocumentUpdate {
                id,
                current_body: body,
                current_body_format: format,
                next_body: document.to_string(),
            })
        })
        .collect();
    if documents.is_empty() {
        return Ok(false);
    }
    let request = SaveGeneratedTitleRequest {
        session_id: note.to_owned(),
        current_title: current,
        next_title: title.to_owned(),
        documents,
    };
    save_generated_title(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)?;
    Ok(true)
}

/// Changes the title that a document starts with, when it does.
fn retitle(document: &mut Value, from: &str, to: &str) -> bool {
    let to = to.trim();
    let Some(first) = document["content"].get_mut(0) else {
        return false;
    };
    let written = plain_text(first);
    if first["type"] != "heading"
        || first["attrs"]["level"] != 1
        || written.trim() != from.trim()
        || written.trim() == to
    {
        return false;
    }
    *first = json!({ "type": "heading", "attrs": { "level": 1 } });
    if !to.is_empty() {
        first["content"] = json!([{ "type": "text", "text": to }]);
    }
    true
}

fn plain_text(node: &Value) -> String {
    let own = node["text"].as_str().unwrap_or_default().to_owned();
    let children = node["content"].as_array().into_iter().flatten();
    children.fold(own, |text, child| text + &plain_text(child))
}

/// Writes the summary into the note, with a title when the note has none, and
/// gives back its text.
pub async fn save_summary(
    db: &Db,
    draft: &Draft,
    summary: PreparedGeneratedSummary,
    title: Option<String>,
    fallback_model: Option<&str>,
) -> anyhow::Result<String> {
    let about = load_about(db, &draft.note).await?;
    let title = title.filter(|_| about.title.trim().is_empty());
    let text = compose_generated_summary(ComposeGeneratedSummaryRequest {
        text: summary.text,
        title: title
            .clone()
            .or(Some(about.title.trim().to_owned()))
            .filter(|title| !title.is_empty()),
        tag_names: summary.tag_names.clone(),
    });
    let document = anlg_tiptap::md_to_tiptap_json(&text).map_err(anyhow::Error::msg)?;
    // Spelled with the sources in place, so that a term never breaks a marker.
    let mut document = attach_sources(document, &draft.sources);
    if !draft.vocabulary.is_empty() {
        spell(&mut document, &draft.vocabulary, draft.fuzzy);
    }

    let place = match (&draft.promise, &draft.new_template) {
        (Some(promise), _) => (promise.body.clone(), promise.body_format.clone()),
        (None, Some((template, name))) => {
            let id = &draft.document.id;
            let emptied =
                replace_summary_template(db.pool(), &draft.note, id, template, name).await?;
            (emptied.body, emptied.body_format)
        }
        (None, None) => sqlx::query_as(
            "SELECT body, body_format FROM session_documents WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(&draft.document.id)
        .fetch_optional(db.pool())
        .await?
        .context("the summary is gone")?,
    };
    save_generated_summary(
        db.pool(),
        SaveGeneratedSummaryRequest {
            session_id: draft.note.clone(),
            owner_user_id: about.owner,
            note_id: draft.document.id.clone(),
            current_body: place.0,
            current_body_format: place.1,
            next_body: document.to_string(),
            tag_names: summary.tag_names,
            title: title.map(|next_title| TitleCorrection {
                current_title: about.title,
                next_title,
            }),
            pending_auto_enhance: draft.promise.as_ref().map(PendingSummary::guard),
        },
    )
    .await
    .map_err(anyhow::Error::msg)?;
    record_generation(
        db.pool(),
        &draft.document.id,
        &draft.signature,
        fallback_model,
    )
    .await?;
    Ok(text)
}

/// Writes the Dictionary's terms as they are, outside code.
fn spell(node: &mut Value, vocabulary: &[VocabularyEntry], fuzzy: FuzzySensitivity) {
    let is_code = |marks: &Value| {
        let mut marks = marks.as_array().into_iter().flatten();
        marks.any(|mark| mark["type"] == "code")
    };
    if node["type"] == "codeBlock" || is_code(&node["marks"]) {
        return;
    }
    if let Some(text) = node["text"].as_str() {
        node["text"] = dictionary_text(text, vocabulary, fuzzy).into();
    }
    for child in node["content"].as_array_mut().into_iter().flatten() {
        spell(child, vocabulary, fuzzy);
    }
}

/// The question about the tasks in a summary, and what its answer is read with.
pub struct Tasks {
    pub system: &'static str,
    pub question: String,
    owners: Vec<Owner>,
    open: Vec<OpenItem>,
}

impl Tasks {
    pub async fn load(db: &Db, note: &str, summary: &str) -> anyhow::Result<Self> {
        let (owner, date, name): (String, String, Option<String>) = sqlx::query_as(
            "SELECT session.owner_user_id,
               COALESCE(NULLIF(session.started_at, ''), session.created_at), self.name
             FROM sessions AS session
             LEFT JOIN humans AS self
               ON self.id = session.owner_user_id AND self.deleted_at IS NULL
             WHERE session.id = ? AND session.deleted_at IS NULL",
        )
        .bind(note)
        .fetch_optional(db.pool())
        .await?
        .context("the note is gone")?;
        let mut owners = Vec::new();
        if !owner.is_empty() {
            owners.push(Owner {
                human_id: owner.clone(),
                name: name.unwrap_or_default().trim().to_owned(),
                is_self: true,
            });
        }
        let others = people(db, note, &owner).await?.into_iter();
        owners.extend(others.map(|person| Owner {
            name: person.display_name.trim().to_owned(),
            human_id: person.human_id,
            is_self: false,
        }));
        let open = Previous::load(db, note)
            .await?
            .map(|previous| previous.open);
        let open = open.unwrap_or_default();
        let day = date.get(..10).unwrap_or_default();
        Ok(Self {
            system: ACTION_ITEMS_PROMPT,
            question: action_items_request(summary, day, &owners, &open),
            owners,
            open,
        })
    }

    /// Puts what the model answered in the task list of the note.
    pub async fn save(&self, db: &Db, draft: &Draft, answer: &str) -> anyhow::Result<()> {
        let found = read_action_items(answer, &self.owners, &self.open, &draft.sources)
            .context("the model did not list the tasks")?;
        save_action_items(db.pool(), &draft.note, &found).await?;
        Ok(())
    }
}
