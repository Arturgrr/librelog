use anlg_dictation_engine::target_app::TargetApp;
use anlg_script_transform::{
    ScriptContext,
    chain::{self, DictationScript},
};

use super::{Message, job::Desk, words};
use crate::{
    i18n::{fill, tr},
    store::DictationChoices,
};

/// The text after the person's scripts that are on. One that fails leaves it as
/// it was, and says so.
pub async fn run(
    desk: &Desk,
    choices: &DictationChoices,
    text: String,
    app: Option<TargetApp>,
) -> String {
    if choices.scripts.is_empty() {
        return text;
    }
    let scripts: Vec<_> = choices
        .scripts
        .iter()
        .map(|script| DictationScript {
            id: script.id.clone(),
            source: script.source.clone(),
            approved: script.approved.clone(),
        })
        .collect();
    let context = ScriptContext {
        app: app.map(|app| app.name),
        language: choices.language.clone(),
    };
    let said = text.clone();
    let done = tokio::task::spawn_blocking(move || chain::run(said, &scripts, &context)).await;
    let done = match done {
        Ok(done) => done,
        Err(error) => {
            tracing::error!(%error, "the scripts of dictation ended");
            return text;
        }
    };
    for failure in done.failures {
        let script = choices.scripts.iter().find(|it| it.id == failure.id);
        let name = script.map_or_else(|| failure.id.into(), |script| script.name());
        let text = tr("The script {name} didn't run, so it changed nothing: {message}");
        let text = fill(text, "name", &name);
        desk.tell(Message::Say(fill(
            text,
            "message",
            &words::in_language(&failure.message),
        )));
    }
    done.text
}
