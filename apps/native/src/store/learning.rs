//! What dictation learns from how the person corrects it: how often a term is
//! used, terms to suggest for the Dictionary, and habits of punctuation.

use anlg_db_core::Db;
use anlg_dictation_core::{
    RecordRequest, SuggestRequest, TermEvent,
    corrections::{FieldText, kept_text},
    punctuation::learn_punctuation,
    record_terms, suggest_terms,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::{
    dictation::some,
    set_setting,
    settings::{Settings, set_settings},
    speech::ranked_terms,
};

const MOST_SUGGESTED: usize = 20;
const MOST_SETTLED: usize = 200;

/// One after the other, for none to write over what another learned.
static LEARNING: Mutex<()> = Mutex::const_new(());

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Suggestions {
    terms: Vec<String>,
    dismissed: Vec<String>,
}

impl Suggestions {
    fn of(settings: &Settings) -> Self {
        serde_json::from_str(&settings.text("dictation_dictionary_suggestions")).unwrap_or_default()
    }

    fn text(&self) -> serde_json::Value {
        serde_json::to_string(self).unwrap_or_default().into()
    }
}

fn learns(settings: &Settings) -> (bool, bool) {
    let open = !settings.is_on("privacy_mode");
    (
        open && settings.is_on("dictation_learning"),
        open && settings.is_on("dictation_learn_punctuation"),
    )
}

fn recorded(settings: &Settings, event: TermEvent) -> serde_json::Value {
    record_terms(RecordRequest {
        now_ms: chrono::Utc::now().timestamp_millis().max(0) as u64,
        dictionary: ranked_terms(settings).dictionary,
        weights: some(settings.text("dictation_term_weights")),
        event,
    })
    .into()
}

/// Counts the terms of the Dictionary that a dictation wrote.
pub async fn learn_used_terms(db: &Db, text: &str) -> anyhow::Result<()> {
    let _turn = LEARNING.lock().await;
    let settings = Settings::load(db).await?;
    if !learns(&settings).0 || text.trim().is_empty() {
        return Ok(());
    }
    let used = TermEvent::Used { text: text.into() };
    set_setting(db, "dictation_term_weights", recorded(&settings, used)).await
}

/// Learns from what the person kept of the text that was `typed`: the field as
/// it was when the dictation began, and as it is a while after.
pub async fn learn_from_correction(
    db: &Db,
    before: &FieldText,
    now: &FieldText,
    typed: &str,
) -> anyhow::Result<()> {
    let _turn = LEARNING.lock().await;
    let settings = Settings::load(db).await?;
    let (terms, punctuation) = learns(&settings);
    let typed = typed.trim();
    let Some(kept) = kept_text(before, now).filter(|kept| kept != typed) else {
        return Ok(());
    };
    if punctuation {
        let habits = some(settings.text("dictation_punctuation_habits"));
        if let Some(learned) = learn_punctuation(typed, &kept, habits.as_deref()) {
            set_setting(db, "dictation_punctuation_habits", learned.into()).await?;
        }
    }
    if !terms {
        return Ok(());
    }
    let mut suggestions = Suggestions::of(&settings);
    let found = suggest_terms(&SuggestRequest {
        inserted: typed.to_owned(),
        kept,
        dictionary: ranked_terms(&settings).dictionary,
        seen: [&suggestions.terms[..], &suggestions.dismissed[..]].concat(),
    });
    if found.is_empty() {
        return Ok(());
    }
    let weights = recorded(
        &settings,
        TermEvent::Corrected {
            terms: found.clone(),
        },
    );
    for term in found {
        let known = suggestions.terms.iter().chain(&suggestions.dismissed);
        if !known
            .into_iter()
            .any(|it| it.to_lowercase() == term.to_lowercase())
        {
            suggestions.terms.push(term);
        }
    }
    let extra = suggestions.terms.len().saturating_sub(MOST_SUGGESTED);
    suggestions.terms.drain(..extra);
    set_settings(
        db,
        [
            (
                "dictation_dictionary_suggestions".to_owned(),
                suggestions.text(),
            ),
            ("dictation_term_weights".to_owned(), weights),
        ],
    )
    .await
}

/// The terms that wait for the person to take them or not.
pub fn suggested_terms(settings: &Settings) -> Vec<String> {
    let mut terms = Suggestions::of(settings).terms;
    terms.truncate(MOST_SUGGESTED);
    terms
}

/// What the person took or did not want, not to be offered again.
pub fn dismissed_terms(settings: &Settings) -> Vec<String> {
    Suggestions::of(settings).dismissed
}

/// Does not offer a term again.
pub async fn settle_suggestion(db: &Db, term: &str) -> anyhow::Result<()> {
    let _turn = LEARNING.lock().await;
    let mut suggestions = Suggestions::of(&Settings::load(db).await?);
    suggestions.terms.retain(|it| it != term);
    suggestions.dismissed.push(term.to_owned());
    let extra = suggestions.dismissed.len().saturating_sub(MOST_SETTLED);
    suggestions.dismissed.drain(..extra);
    set_setting(db, "dictation_dictionary_suggestions", suggestions.text()).await
}

#[cfg(test)]
mod tests {
    use super::{super::Store, *};

    fn field(before: &str, after: &str) -> FieldText {
        FieldText {
            before: before.into(),
            selected: String::new(),
            after: after.into(),
        }
    }

    #[test]
    fn corrections_suggest_terms_until_they_are_settled() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store
            .block_on(|db| async move {
                set_setting(&db, "dictation_learning", true.into()).await?;
                let start = field("Dear all, ", "");
                let now = field("Dear all, we use Kubernetes here", "");
                let typed = "we use cooper netties here";
                learn_from_correction(&db, &start, &now, typed).await?;
                let suggested = suggested_terms(&Settings::load(&db).await?);
                assert_eq!(suggested, ["Kubernetes"]);
                settle_suggestion(&db, "Kubernetes").await?;
                learn_from_correction(&db, &start, &now, typed).await?;
                assert!(suggested_terms(&Settings::load(&db).await?).is_empty());
                anyhow::Ok(())
            })
            .unwrap();
    }

    #[test]
    fn the_same_punctuation_fixed_three_times_is_learned() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store
            .block_on(|db| async move {
                set_setting(&db, "dictation_learn_punctuation", true.into()).await?;
                for _ in 0..3 {
                    let (start, now) = (field("", ""), field("see you soon", ""));
                    learn_from_correction(&db, &start, &now, "see you soon.").await?;
                }
                let habits = Settings::load(&db)
                    .await?
                    .text("dictation_punctuation_habits");
                assert!(!habits.is_empty());
                anyhow::Ok(())
            })
            .unwrap();
    }
}
