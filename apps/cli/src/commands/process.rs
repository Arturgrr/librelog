use std::io::Read;

use crate::cli::Processing;
use crate::local_api::LocalApi;
use crate::{Error, Result, output};

/// Runs `text`, or standard input for none or `-`, through dictation's rules
/// or rules and AI cleanup in the running app, and prints the result.
pub async fn run(
    api: &LocalApi,
    text: Option<String>,
    processing: Processing,
    language: Option<String>,
    json: bool,
) -> Result<()> {
    let text = match text.as_deref() {
        None | Some("-") => {
            let mut input = String::new();
            std::io::stdin()
                .read_to_string(&mut input)
                .map_err(|error| Error::InvalidRequest(format!("could not read stdin: {error}")))?;
            input
        }
        Some(text) => text.to_string(),
    };
    if processing == Processing::None {
        return Err(Error::InvalidRequest(
            "--processing must be rules or cleanup".into(),
        ));
    }
    let mut body = serde_json::json!({ "text": text, "processing": processing.as_str() });
    if let Some(language) = language {
        body["language"] = language.into();
    }
    // AI cleanup takes as long as its model does, so it waits as the app does.
    let answer = api.post_json("/v1/text/process", Some(body), None).await?;
    if json {
        output::emit(&output::json("text.process", &answer, None)?);
    } else {
        output::emit(answer["text"].as_str().unwrap_or_default());
    }
    Ok(())
}
