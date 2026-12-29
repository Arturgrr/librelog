use anlg_db_core::Db;
use anlg_llm_client::Request;

use crate::{
    i18n::tr,
    models::Here,
    store::{self, Keys, name_chat},
};

const FALLBACK: usize = 50;
const GENERATED: usize = 60;
const READ: usize = 4_000;
const SYSTEM: &str = "Write a concise chat title from the user's first message. Use the same language as the request. Return only the title, with no quotes, emoji, markdown, or ending punctuation. Keep it under 6 words.";

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(title: &str, most: usize) -> String {
    if title.chars().count() <= most {
        return title.to_owned();
    }
    let short: String = title.chars().take(most - 3).collect();
    let short = short.trim_end();
    let end = short
        .rfind(' ')
        .filter(|end| short[..*end].chars().count() > most / 2);
    format!("{}...", &short[..end.unwrap_or(short.len())])
}

/// What a conversation is called until a model names it.
pub fn fallback_title(question: &str) -> String {
    match &*one_line(question) {
        "" => tr("New chat").to_string(),
        title => cut(title, FALLBACK),
    }
}

/// The first line that a model wrote, without what it was told to leave out.
fn read_title(answer: &str) -> Option<String> {
    let line = answer
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let line = one_line(line);
    let digits = line.trim_start_matches(|it: char| it.is_ascii_digit());
    let line = match digits.strip_prefix(['.', ')']) {
        Some(rest) if digits.len() < line.len() => rest.trim_start(),
        _ => &line,
    };
    let line = line.strip_prefix(['-', '*', '#']).unwrap_or(line).trim();
    let quotes = ['"', '\'', '`'];
    let line = line.trim_matches(quotes);
    let title = line.trim_end_matches(['.', '!', '?']).trim();
    (!title.is_empty()).then(|| cut(title, GENERATED))
}

/// Gives a conversation a title from its first question, unless it got another
/// one meanwhile.
pub async fn generate_title(
    db: &Db,
    keys: &Keys,
    here: &Here,
    chat: &str,
    now: &str,
    question: &str,
) -> anyhow::Result<()> {
    let question: String = one_line(question).chars().take(READ).collect();
    let writers = store::load_writers(db, keys, None).await?;
    let model = here.reach(&writers.model).await?;
    let request = Request {
        system: SYSTEM.to_owned(),
        prompt: format!("Initial request:\n{question}"),
        max_tokens: Some(32),
        ..Request::default()
    };
    let answer = anlg_llm_client::answer(&writers.http, &model.model, request).await?;
    if let Some(title) = read_title(&answer) {
        name_chat(db, chat, now, &title).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_short_and_plain() {
        assert_eq!(
            read_title("\n1. \"Plan for May.\"\nMore"),
            Some("Plan for May".into())
        );
        assert_eq!(read_title("- **"), Some("**".into()));
        assert_eq!(read_title(" \n"), None);
        assert_eq!(fallback_title("  a\n b "), "a b");
        let long = fallback_title(&"word ".repeat(20));
        assert!(long.ends_with("word...") && long.chars().count() <= 50);
    }
}
