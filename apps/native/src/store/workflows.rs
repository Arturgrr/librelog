//! The automations a person makes, kept as the current app keeps them.

use std::collections::HashSet;

use anlg_automation_runtime::{
    AutomationPlan, AutomationRunRecord, AutomationStep, AutomationTrigger, ScheduleFrequency,
    WorkflowSchedule,
};
use anlg_db_core::Db;
use anlg_meeting_files::MarkdownExportOptions;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Settings, folders::moved, is_under, set_settings};

const WORKFLOWS: &str = "automation_workflows";
/// What the versions before these triggers and steps can't read.
const EXTENDED: &str = "automation_workflows_extended";
/// Named for the first trigger that ran once in each note.
const RAN: &str = "$.speakers_named_workflow_ids";
const MOST_PROCESSED: usize = 50;

/// One change at a time, as each reads the list and writes it whole.
static CHANGES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    #[default]
    NoteEnhanced,
    MeetingCompleted,
    SpeakersNamed,
    /// The note was put in a folder.
    Tagged,
    Schedule,
}

impl From<AutomationTrigger> for Trigger {
    fn from(trigger: AutomationTrigger) -> Self {
        match trigger {
            AutomationTrigger::NoteEnhanced => Self::NoteEnhanced,
            AutomationTrigger::MeetingCompleted => Self::MeetingCompleted,
            AutomationTrigger::SpeakersNamed => Self::SpeakersNamed,
            AutomationTrigger::Tagged => Self::Tagged,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Day,
    #[default]
    #[serde(other)]
    Week,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    MarkdownExport {
        #[serde(default)]
        directory: String,
        #[serde(default)]
        options: Option<MarkdownExportOptions>,
    },
    SummaryTemplate {
        #[serde(default)]
        template_id: String,
    },
    RegenerateSummary,
    MoveToFolder {
        #[serde(default)]
        folder_path: String,
    },
    MeetingDigest {
        #[serde(default)]
        period: Period,
        /// Where the note goes; empty for no folder.
        #[serde(default)]
        folder_path: String,
    },
}

impl Action {
    /// Whether it makes sense when `trigger` happens. A schedule has no note of
    /// its own, and a summary written again after a summary would never end.
    pub fn goes_with(&self, trigger: Trigger) -> bool {
        match self {
            Self::MeetingDigest { .. } => trigger == Trigger::Schedule,
            _ if trigger == Trigger::Schedule => false,
            Self::SummaryTemplate { .. } => trigger == Trigger::MeetingCompleted,
            Self::RegenerateSummary => trigger == Trigger::SpeakersNamed,
            Self::MarkdownExport { .. } | Self::MoveToFolder { .. } => true,
        }
    }

    pub fn is_ready(&self) -> bool {
        match self {
            Self::MarkdownExport { directory, options } => {
                !directory.trim().is_empty() && options.as_ref().is_none_or(exports_something)
            }
            Self::SummaryTemplate { template_id } => !template_id.is_empty(),
            Self::MoveToFolder { folder_path } => !folder_path.trim().is_empty(),
            Self::RegenerateSummary | Self::MeetingDigest { .. } => true,
        }
    }

    /// The template of a summary is read when it is written.
    fn runs(&self, trigger: Trigger) -> bool {
        !matches!(self, Self::SummaryTemplate { .. }) && self.goes_with(trigger)
    }
}

pub fn exports_something(options: &MarkdownExportOptions) -> bool {
    options.include_memo
        || options.include_summary
        || options.include_transcript
        || options.include_action_items
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    #[serde(flatten)]
    pub action: Action,
}

impl Step {
    pub fn new(action: Action) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            action,
        }
    }
}

/// The type of note that an automation is for; none for every note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conditions {
    pub note_type_id: Option<String>,
    pub note_subtype_id: Option<String>,
}

impl Conditions {
    /// Whether a note with this type and subtype is one of them.
    pub fn allow(&self, kind: &str, sub: &str) -> bool {
        self.note_type_id.as_ref().is_none_or(|it| it == kind)
            && self.note_subtype_id.as_ref().is_none_or(|it| it == sub)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workflow {
    pub id: String,
    pub title: String,
    pub enabled: bool,
    pub trigger: Trigger,
    /// Read only when it runs on a schedule.
    pub schedule: WorkflowSchedule,
    /// The folder that a note has to be put in, or one above it.
    pub tag: String,
    pub conditions: Conditions,
    pub steps: Vec<Step>,
    pub last_run: Option<AutomationRunRecord>,
    #[serde(rename = "processedSessionIds")]
    pub processed: Vec<String>,
    #[serde(rename = "chatGroupId")]
    pub chat: Option<String>,
}

fn friday_evening() -> WorkflowSchedule {
    WorkflowSchedule {
        frequency: ScheduleFrequency::Weekly,
        weekday: 5,
        time: "17:00".into(),
    }
}

pub fn is_time(text: &str) -> bool {
    text.len() == 5 && chrono::NaiveTime::parse_from_str(text, "%H:%M").is_ok()
}

fn is_schedule(schedule: &WorkflowSchedule) -> bool {
    is_time(&schedule.time) && schedule.weekday <= 6
}

impl Workflow {
    pub fn new(title: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.to_owned(),
            enabled: false,
            trigger: Trigger::default(),
            schedule: friday_evening(),
            tag: String::new(),
            conditions: Conditions::default(),
            steps: Vec::new(),
            last_run: None,
            processed: Vec::new(),
            chat: None,
        }
    }

    /// What is stored may be of an older or a newer version.
    fn parse(value: &Value) -> Option<Self> {
        let read = |key: &str| value.get(key).cloned().unwrap_or_default();
        let schedule = &value["schedule"];
        let usual = friday_evening();
        let schedule = WorkflowSchedule {
            frequency: match schedule["frequency"].as_str() {
                Some("daily") => ScheduleFrequency::Daily,
                _ => usual.frequency,
            },
            weekday: schedule["weekday"]
                .as_u64()
                .map_or(usual.weekday, |day| u32::try_from(day).unwrap_or(u32::MAX)),
            time: schedule["time"].as_str().unwrap_or(&usual.time).to_owned(),
        };
        let told = |value: &Value| {
            value
                .as_str()
                .filter(|it| !it.is_empty())
                .map(str::to_owned)
        };
        let note_type_id = told(&value["conditions"]["noteTypeId"]);
        Some(Self {
            id: value["id"].as_str()?.to_owned(),
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            enabled: value["enabled"] == true,
            trigger: serde_json::from_value(read("trigger")).unwrap_or_default(),
            schedule: Some(schedule)
                .filter(is_schedule)
                .unwrap_or_else(friday_evening),
            tag: value["tag"].as_str().unwrap_or_default().to_owned(),
            conditions: Conditions {
                note_subtype_id: note_type_id
                    .is_some()
                    .then(|| told(&value["conditions"]["noteSubtypeId"]))
                    .flatten(),
                note_type_id,
            },
            steps: each(&value["steps"], |step| {
                serde_json::from_value(step.clone()).ok()
            }),
            last_run: serde_json::from_value(read("lastRun")).ok(),
            processed: each(&value["processedSessionIds"], |id| {
                id.as_str().map(str::to_owned)
            }),
            chat: told(&value["chatGroupId"]),
        })
    }

    pub fn is_ready(&self) -> bool {
        !self.steps.is_empty()
            && (self.trigger != Trigger::Schedule || is_schedule(&self.schedule))
            && (self.trigger != Trigger::Tagged || !self.tag.is_empty())
            && self
                .steps
                .iter()
                .all(|step| step.action.is_ready() && step.action.goes_with(self.trigger))
    }

    /// Whether it has something to do when `trigger` happens.
    pub fn answers(&self, trigger: Trigger) -> bool {
        self.enabled
            && self.trigger == trigger
            && self.steps.iter().any(|step| step.action.runs(trigger))
    }

    /// As what decides the runs reads it, for one about `note`.
    pub fn plan(&self, note: Option<&str>) -> AutomationPlan {
        AutomationPlan {
            id: self.id.clone(),
            conditional: self.conditions.note_type_id.is_some() || self.trigger == Trigger::Tagged,
            schedule: self.schedule.clone(),
            steps: self
                .steps
                .iter()
                .filter(|step| step.action.runs(self.trigger))
                .map(|step| AutomationStep {
                    id: step.id.clone(),
                    exports: matches!(step.action, Action::MarkdownExport { .. }),
                })
                .collect(),
            last_run_at: self.last_run.as_ref().map(|run| run.at.clone()),
            processed: note.is_some_and(|note| self.processed.iter().any(|it| it == note)),
        }
    }

    pub fn has_run_for(&mut self, note: &str) {
        if !self.processed.iter().any(|it| it == note) {
            self.processed.push(note.to_owned());
            let extra = self.processed.len().saturating_sub(MOST_PROCESSED);
            self.processed.drain(..extra);
        }
    }

    fn is_old(&self) -> bool {
        matches!(
            self.trigger,
            Trigger::NoteEnhanced | Trigger::MeetingCompleted
        ) && self.conditions.note_type_id.is_none()
            && self
                .steps
                .iter()
                .all(|step| matches!(step.action, Action::MarkdownExport { .. }))
    }
}

fn each<T>(list: &Value, read: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(read)
        .collect()
}

/// Every automation, in the order of the list.
pub fn workflows(settings: &Settings) -> Vec<Workflow> {
    let read = |key| serde_json::from_str::<Value>(&settings.text(key)).unwrap_or_default();
    let extended = read(EXTENDED);
    let mut list = each(&extended["workflows"], Workflow::parse);
    let known: HashSet<_> = list.iter().map(|it| it.id.clone()).collect();
    let old = each(&read(WORKFLOWS), Workflow::parse);
    list.extend(old.into_iter().filter(|it| !known.contains(&it.id)));
    let order = each(&extended["order"], |id| id.as_str().map(str::to_owned));
    // What an older version added goes first, as it puts it.
    list.sort_by_key(|it| {
        order
            .iter()
            .position(|id| *id == it.id)
            .map(|place| place + 1)
    });
    list
}

fn stored(list: &[Workflow]) -> [(String, Value); 2] {
    let (old, extended): (Vec<_>, Vec<_>) = list.iter().partition(|it| it.is_old());
    let order: Vec<_> = list.iter().map(|it| &it.id).collect();
    [
        (WORKFLOWS.into(), json!(old).to_string().into()),
        (
            EXTENDED.into(),
            json!({ "order": order, "workflows": extended })
                .to_string()
                .into(),
        ),
    ]
}

/// Changes the list, and stores it when it is another one then.
pub async fn change_workflows(
    db: &Db,
    change: impl FnOnce(&mut Vec<Workflow>),
) -> anyhow::Result<()> {
    let _one = CHANGES.lock().await;
    let mut list = workflows(&Settings::load(db).await?);
    let before = list.clone();
    change(&mut list);
    if list == before {
        return Ok(());
    }
    set_settings(db, stored(&list)).await
}

/// Stores what the person made of an automation. How it ran and its conversation
/// are not theirs to change, and one that is not complete is off.
pub async fn save_workflow(db: &Db, mut next: Workflow) -> anyhow::Result<()> {
    next.enabled = next.enabled && next.is_ready();
    change_workflows(db, |list| {
        match list.iter_mut().find(|it| it.id == next.id) {
            Some(before) => {
                next.last_run = before.last_run.take();
                next.processed = std::mem::take(&mut before.processed);
                next.chat = before.chat.take();
                *before = next;
            }
            None => list.insert(0, next),
        }
    })
    .await
}

/// Deletes an automation and what was said about it.
pub async fn delete_workflow(db: &Db, id: &str) -> anyhow::Result<()> {
    let mut chat = None;
    change_workflows(db, |list| {
        let at = list.iter().position(|it| it.id == id);
        chat = at.and_then(|at| list.remove(at).chat);
    })
    .await?;
    match chat {
        Some(chat) => super::delete_chat(db, &chat).await,
        None => Ok(()),
    }
}

/// Follows a folder that moved or is gone.
pub(super) async fn follow_folder(db: &Db, from: &str, to: Option<&str>) -> anyhow::Result<()> {
    let from_key = anlg_db_app::folder_key(from);
    // An automation from before kept the name of the folder as a tag.
    let follow = |path: &str| {
        if is_under(path, from) || !is_under(&anlg_db_app::folder_key(path), &from_key) {
            moved(path, from, to).unwrap_or_default()
        } else {
            let below = path.split('/').skip(from.split('/').count());
            let path = std::iter::once(from).chain(below).collect::<Vec<_>>();
            moved(&path.join("/"), from, to).unwrap_or_default()
        }
    };
    change_workflows(db, |list| {
        for workflow in list {
            if !workflow.tag.is_empty() {
                workflow.tag = follow(&workflow.tag);
                // Without its folder it waits for the person to choose another.
                workflow.enabled &= !workflow.tag.is_empty();
            }
            for step in &mut workflow.steps {
                if let Action::MoveToFolder { folder_path }
                | Action::MeetingDigest { folder_path, .. } = &mut step.action
                    && !folder_path.is_empty()
                {
                    *folder_path = follow(folder_path);
                }
            }
        }
    })
    .await
}

/// The type and the subtype that a note has.
pub async fn type_of_note(db: &Db, note: &str) -> anyhow::Result<(String, String)> {
    let types = super::load_note_types(db, Some(note)).await?;
    Ok(types.chosen)
}

/// Whether the note is in the folder that an automation waits for.
pub async fn is_filed_in(db: &Db, note: &str, folder: &str) -> anyhow::Result<bool> {
    let (_, folders, _) = super::filed(db, note).await?;
    let folder = anlg_db_app::folder_key(folder);
    Ok(folders
        .iter()
        .any(|path| is_under(&anlg_db_app::folder_key(path), &folder)))
}

/// The template that the automations give to the summary of a note: the one for
/// its subtype, then for its type, then for every note.
pub(super) async fn workflow_template(
    db: &Db,
    settings: &Settings,
    note: &str,
) -> anyhow::Result<Option<String>> {
    let mut found: Vec<_> = workflows(settings)
        .into_iter()
        .filter(|it| it.enabled && it.trigger == Trigger::MeetingCompleted)
        .flat_map(|it| {
            let conditions = it.conditions;
            it.steps
                .into_iter()
                .filter_map(move |step| match step.action {
                    Action::SummaryTemplate { template_id } if !template_id.is_empty() => {
                        Some((conditions.clone(), template_id))
                    }
                    _ => None,
                })
        })
        .collect();
    if found.is_empty() {
        return Ok(None);
    }
    let (kind, sub) = type_of_note(db, note).await?;
    found.retain(|(conditions, _)| conditions.allow(&kind, &sub));
    found.sort_by_key(|(it, _)| (it.note_subtype_id.is_none(), it.note_type_id.is_none()));
    for (_, template) in found {
        let there: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM templates WHERE id = ?)")
                .bind(&template)
                .fetch_one(db.pool())
                .await?;
        if there {
            return Ok(Some(template));
        }
    }
    Ok(None)
}

/// Whether an automation that runs once in each note did in this one.
pub async fn has_ran(db: &Db, note: &str, workflow: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM sessions, json_each(
             CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END, ?3) AS ran
           WHERE sessions.id = ?1 AND ran.value = ?2)",
    )
    .bind(note)
    .bind(workflow)
    .bind(RAN)
    .fetch_one(db.pool())
    .await?)
}

pub async fn mark_ran(db: &Db, note: &str, workflow: &str) -> anyhow::Result<()> {
    if has_ran(db, note, workflow).await? {
        return Ok(());
    }
    sqlx::query(
        "UPDATE sessions SET metadata_json = json_set(
           CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END, ?1,
           json_insert(CASE WHEN json_valid(metadata_json)
             THEN COALESCE(json_extract(metadata_json, ?1), '[]') ELSE '[]' END, '$[#]', ?2))
         WHERE id = ?3 AND deleted_at IS NULL",
    )
    .bind(RAN)
    .bind(workflow)
    .bind(note)
    .execute(db.pool())
    .await?;
    Ok(())
}
