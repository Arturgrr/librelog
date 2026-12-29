use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Outcome, Question, Toolbox, error, failed};
use crate::{
    assistant::{drafts::EventDraft, skills::Skill},
    store::{Settings, set_settings},
    views::settings,
};

const LONGEST_DICTATION: usize = 2_000;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct SearchDictations {
    query: String,
    since: Option<String>,
    until: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
pub(super) struct SearchContacts {
    query: String,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct SearchKnowledge {
    query: String,
    limit: Option<usize>,
}

#[derive(Deserialize)]
pub(super) struct AddTerms {
    terms: Vec<String>,
    #[serde(default)]
    misheard_as: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct AddReplacement {
    from: String,
    to: String,
}

#[derive(Deserialize)]
pub(super) struct ChangeSetting {
    key: String,
    value: Value,
}

#[derive(Deserialize)]
pub(super) struct LoadSkill {
    name: String,
}

#[derive(Deserialize)]
pub(super) struct Email {
    #[serde(default)]
    subject: String,
    #[serde(default)]
    body: String,
}

/// The draft is shown to the person, who opens it in their own app.
pub(super) fn check_email(email: Email) -> Value {
    if email.subject.trim().is_empty() && email.body.trim().is_empty() {
        error("The email needs a subject or a body.")
    } else {
        json!({"status": "ok"})
    }
}

pub(super) fn check_event(input: &Value) -> Value {
    match EventDraft::read(input) {
        Ok(_) => json!({"status": "ok"}),
        Err(message) => error(&message),
    }
}

/// A setting that the assistant may change once the person says yes. The ones
/// that delete data, run commands, open the network or hold the person's own
/// words are left out on purpose.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Editable {
    pub key: String,
    #[serde(rename = "type")]
    kind: String,
    pub description: String,
    default: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    integer: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    synced: Option<bool>,
}

static EDITABLE: LazyLock<Vec<Editable>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../desktop/src/settings/agent-editable.json"
    ))
    .expect("the settings that the assistant may change")
});

pub fn editable(key: &str) -> Option<&'static Editable> {
    EDITABLE.iter().find(|setting| setting.key == key)
}

/// The value as the setting keeps it, from its type or as it is typed.
fn check(key: &str, value: &Value) -> Result<Value, String> {
    let Some(setting) = editable(key) else {
        let keys: Vec<_> = EDITABLE.iter().map(|it| &*it.key).collect();
        return Err(format!(
            "\"{key}\" can't be changed from the chat. Settings that can: {}.",
            keys.join(", ")
        ));
    };
    if Settings::is_managed(key) {
        return Err(format!(
            "\"{key}\" is managed by the person's organization and can't be changed."
        ));
    }
    let text = value.as_str().map(str::trim);
    match &*setting.kind {
        "boolean" => match (value, text) {
            (Value::Bool(on), _) => Ok((*on).into()),
            (_, Some("true")) => Ok(true.into()),
            (_, Some("false")) => Ok(false.into()),
            _ => Err(format!("{key} takes true or false.")),
        },
        "number" => {
            let number = value.as_f64().or_else(|| text?.parse().ok());
            let whole = setting.integer == Some(true);
            let (min, max) = (setting.min, setting.max);
            number
                .filter(|it: &f64| {
                    it.is_finite()
                        && min.is_none_or(|min| *it >= min)
                        && max.is_none_or(|max| *it <= max)
                        && (!whole || it.fract() == 0.)
                })
                .map(|it| {
                    if it.fract() == 0. {
                        json!(it as i64)
                    } else {
                        json!(it)
                    }
                })
                .ok_or_else(|| {
                    format!(
                        "{key} takes {} from {} to {}.",
                        if whole { "a whole number" } else { "a number" },
                        min.unwrap_or(f64::NEG_INFINITY),
                        max.unwrap_or(f64::INFINITY),
                    )
                })
        }
        _ => text
            .filter(|text| setting.options.iter().any(|option| option == text))
            .map(Value::from)
            .ok_or_else(|| format!("{key} takes one of: {}.", setting.options.join(", "))),
    }
}

fn same_value(one: &Value, other: &Value) -> bool {
    one == other || (one.is_number() && one.as_f64() == other.as_f64())
}

/// A topic of what the app learned from the meetings.
#[derive(Deserialize)]
struct Topic {
    title: String,
    facts: Vec<Value>,
}

fn normal(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

impl Toolbox {
    async fn settings(&self) -> Result<Settings, String> {
        Settings::load(&self.db).await.map_err(failed)
    }

    async fn store(&self, values: Vec<(&'static str, Value)>) -> Result<(), String> {
        let values: Vec<_> = values
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        set_settings(&self.db, values).await.map_err(failed)
    }

    pub(super) async fn search_dictations(&self, input: SearchDictations) -> Outcome {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT id, created_at, target_app_name, final_text FROM dictation_history
             WHERE final_text <> ''",
        );
        for word in input.query.split_whitespace().take(8) {
            let mut pattern = String::from("%");
            for letter in word.chars() {
                if "\\%_".contains(letter) {
                    pattern.push('\\');
                }
                pattern.push(letter);
            }
            pattern.push('%');
            query.push(" AND (final_text LIKE ");
            query.push_bind(pattern.clone());
            query.push(" ESCAPE '\\' OR raw_text LIKE ");
            query.push_bind(pattern);
            query.push(" ESCAPE '\\')");
        }
        if let Some(since) = input.since {
            query.push(" AND created_at >= ").push_bind(since);
        }
        if let Some(until) = input.until {
            query.push(" AND created_at < ").push_bind(until);
        }
        query.push(" ORDER BY created_at DESC LIMIT ");
        query.push_bind(input.limit.unwrap_or(20).clamp(1, 50));
        let rows: Vec<(String, String, Option<String>, String)> = query
            .build_query_as()
            .fetch_all(self.db.pool())
            .await
            .map_err(failed)?;
        let results = rows.into_iter().map(|(id, date, app, text)| {
            let text = match text.char_indices().nth(LONGEST_DICTATION) {
                Some((end, _)) => format!("{}…", &text[..end]),
                None => text,
            };
            json!({"id": id, "date": date, "app": app, "text": text})
        });
        Ok(json!({"results": results.collect::<Vec<_>>()}))
    }

    pub(super) async fn search_contacts(&self, input: SearchContacts) -> Outcome {
        let wanted = input.query.trim().to_lowercase();
        let contacts = crate::store::load_contacts(&self.db).await;
        let contacts = contacts.map_err(failed)?;
        let mut people: Vec<_> = contacts
            .people
            .iter()
            .map(|person| (person, contacts.organization(&person.organization_id)))
            .filter(|(person, organization)| {
                let organization = organization.map_or("", |it| &it.name);
                [
                    &person.name,
                    &person.email,
                    &person.phone,
                    &person.job_title,
                    &person.memo,
                ]
                .into_iter()
                .map(String::as_str)
                .chain([organization])
                .chain(person.more_emails.iter().map(String::as_str))
                .any(|text| text.to_lowercase().contains(&wanted))
            })
            .collect();
        people.sort_by(|(one, _), (other, _)| other.created_at.cmp(&one.created_at));
        let some = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        let limit = input.limit.unwrap_or(8).clamp(1, 20) as usize;
        let results = people
            .into_iter()
            .take(limit)
            .map(|(person, organization)| {
                json!({
                    "id": person.id,
                    "name": person.name,
                    "email": some(&person.email),
                    "phone": some(&person.phone),
                    "jobTitle": some(&person.job_title),
                    "organization": organization.and_then(|it| some(&it.name)),
                    "memo": some(&person.memo),
                })
            });
        Ok(json!({"query": input.query, "results": results.collect::<Vec<_>>()}))
    }

    pub(super) async fn search_knowledge(&self, input: SearchKnowledge) -> Outcome {
        let settings = self.settings().await?;
        if !settings.is_on("knowledge_base_enabled") {
            return Ok(json!({
                "status": "off",
                "message": "The knowledge base is off. The user can turn it on in Automations.",
                "topics": [],
            }));
        }
        let topics = settings.list("knowledge_base_topics").into_iter();
        let topics = topics.filter_map(|topic| Topic::deserialize(topic).ok());
        let query = normal(&input.query);
        let words: Vec<_> = query.split(' ').filter(|word| !word.is_empty()).collect();
        let mut found: Vec<_> = topics
            .map(|mut topic| {
                let title = normal(&topic.title);
                topic.facts.retain(|fact| {
                    let text = fact["text"].as_str().unwrap_or_default();
                    let whole = format!("{title} {}", normal(text));
                    let note = fact["sessionId"].as_str().unwrap_or_default();
                    self.reach.has(note) && words.iter().all(|word| whole.contains(word))
                });
                let named = words.iter().filter(|word| title.contains(**word)).count();
                (named * 10 + topic.facts.len(), topic)
            })
            .filter(|(_, topic)| !topic.facts.is_empty())
            .collect();
        if !words.is_empty() {
            found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        }
        let limit = input.limit.unwrap_or(8).clamp(1, 20);
        let topics = found.into_iter().take(limit).map(|(_, topic)| {
            let facts = topic.facts.iter().map(|fact| {
                let mut out = json!({
                    "text": fact["text"],
                    "meeting_id": fact["sessionId"],
                    "meeting_title": fact["meetingTitle"],
                    "date": fact["date"],
                });
                let quote = fact["quote"].as_str().filter(|quote| !quote.is_empty());
                if let Some(quote) = quote {
                    out["quote"] = quote.into();
                }
                if !fact["check"].is_null() {
                    out["quote_check"] = fact["check"].clone();
                }
                out
            });
            json!({"title": topic.title, "facts": facts.collect::<Vec<_>>()})
        });
        Ok(json!({"status": "ok", "topics": topics.collect::<Vec<_>>()}))
    }

    pub(super) async fn add_terms(&self, input: AddTerms) -> Outcome {
        let settings = self.settings().await?;
        let (values, added, total) =
            settings::with_more_terms(&settings, &input.terms, &input.misheard_as);
        self.store(values.into()).await?;
        Ok(json!({"added": added, "total": total}))
    }

    pub(super) async fn add_replacement(&self, input: AddReplacement) -> Outcome {
        let settings = self.settings().await?;
        let (from, to) = (input.from.trim(), input.to.trim());
        if from.is_empty() || to.is_empty() {
            return Err("A replacement needs both texts.".into());
        }
        let (value, replaced) = settings::with_replacement(&settings, from, to)
            .ok_or("The replacements list is full.")?;
        self.store(vec![value]).await?;
        Ok(json!({"from": from, "to": to, "replaced": replaced}))
    }

    pub(super) async fn get_settings(&self) -> Outcome {
        let settings = self.settings().await?;
        let list = EDITABLE.iter().map(|setting| {
            let mut out = json!(setting);
            let value = settings.chosen(&setting.key);
            out["value"] = value.unwrap_or_else(|| setting.default.clone());
            out
        });
        Ok(json!({"settings": list.collect::<Vec<_>>()}))
    }

    pub(super) async fn change_setting(&self, call: &str, input: ChangeSetting) -> Outcome {
        let value = match check(&input.key, &input.value) {
            Ok(value) => value,
            Err(message) => return Ok(error(&message)),
        };
        let key = input.key;
        let now = self.settings().await?.chosen(&key);
        let default = editable(&key).map(|setting| setting.default.clone());
        let previous = now.or(default).unwrap_or_default();
        if same_value(&previous, &value) {
            return Ok(json!({"status": "unchanged", "key": key, "value": value}));
        }
        let agreed = self.ask(Question::Setting {
            call: call.to_owned(),
            key: key.clone(),
            value: value.clone(),
        });
        if !agreed.await {
            return Ok(json!({"status": "declined", "key": key}));
        }
        set_settings(&self.db, [(key.clone(), value.clone())])
            .await
            .map_err(failed)?;
        Ok(json!({"status": "applied", "key": key, "previous": previous, "value": value}))
    }

    pub(super) async fn load_skill(&self, input: LoadSkill) -> Outcome {
        let skills = Skill::all(&self.settings().await?);
        let wanted = input.name.trim().to_lowercase();
        let on = || skills.iter().filter(|skill| skill.enabled);
        Ok(
            match on().find(|skill| skill.name.to_lowercase() == wanted) {
                Some(skill) => json!({
                    "status": "ok", "name": skill.name, "instructions": skill.content,
                }),
                None => {
                    let names: Vec<_> = on().map(|skill| &*skill.name).collect();
                    let names = if names.is_empty() {
                        "none".to_owned()
                    } else {
                        names.join(", ")
                    };
                    error(&format!(
                        "No skill named \"{}\". Skills: {names}.",
                        input.name
                    ))
                }
            },
        )
    }
}
