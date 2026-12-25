//! The person's own scripts over the dictated text (`script-transform`).

use anlg_script_transform::{ScriptAccess, ScriptContext};
use serde::{Deserialize, Serialize};

/// One script, as Settings keeps it.
#[derive(Clone, Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationScript {
    pub id: String,
    pub source: String,
    /// The [`ScriptAccess::hash`] of the source the person let use the
    /// network; any other source runs without it.
    pub approved: Option<String>,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScriptCheck {
    pub access: ScriptAccess,
    /// Why it doesn't load, with where in the script.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScriptFailure {
    pub id: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScriptsOutcome {
    pub text: String,
    /// The scripts that failed: the text passed them by unchanged.
    pub failures: Vec<ScriptFailure>,
    /// What the scripts wrote to the console.
    pub logs: Vec<String>,
}

pub fn check(source: &str) -> ScriptCheck {
    ScriptCheck {
        access: anlg_script_transform::access(source),
        error: anlg_script_transform::check(source).err(),
    }
}

/// `text` through every script in order. One that fails, or gives back
/// nothing, is skipped: a script never loses what was said.
pub fn run(text: String, scripts: &[DictationScript], context: &ScriptContext) -> ScriptsOutcome {
    let mut outcome = ScriptsOutcome {
        text,
        failures: Vec::new(),
        logs: Vec::new(),
    };
    if anlg_managed_policy::disables(anlg_managed_policy::Feature::Transformations) {
        return outcome;
    }
    for script in scripts {
        let network = script.approved.as_deref()
            == Some(anlg_script_transform::access(&script.source).hash.as_str());
        let result = anlg_script_transform::run(&script.source, &outcome.text, context, network)
            .and_then(|output| {
                outcome.logs.extend(output.logs);
                if output.text.trim().is_empty() {
                    Err("the script returned no text".into())
                } else {
                    Ok(output.text)
                }
            });
        match result {
            Ok(text) => outcome.text = text,
            Err(message) => outcome.failures.push(ScriptFailure {
                id: script.id.clone(),
                message,
            }),
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(id: &str, source: &str) -> DictationScript {
        DictationScript {
            id: id.into(),
            source: source.into(),
            approved: None,
        }
    }

    #[test]
    fn scripts_run_in_order_and_a_failing_one_keeps_the_text() {
        let outcome = run(
            "olá".into(),
            &[
                script("a", "export default (t: string) => t + '!'"),
                script("broken", "export default () => { throw new Error('no') }"),
                script("empty", "export default () => ''"),
                script("b", "export default (t: string) => t.toUpperCase()"),
            ],
            &ScriptContext::default(),
        );
        assert_eq!(outcome.text, "OLÁ!");
        let failed: Vec<&str> = outcome.failures.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(failed, ["broken", "empty"]);
    }

    #[test]
    fn an_approval_for_other_source_gives_no_network() {
        let source = "export default async () => (await fetch('http://127.0.0.1:9')).text()";
        let old = DictationScript {
            approved: Some(anlg_script_transform::access("fetch(1)").hash),
            ..script("a", source)
        };
        let outcome = run("x".into(), &[old], &ScriptContext::default());
        assert!(outcome.failures[0].message.contains("isn't allowed"));
    }
}
