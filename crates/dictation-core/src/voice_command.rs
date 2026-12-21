//! A dictation that is a command for the computer instead of text: it starts with the command
//! word ("command" or "comando", or the person's own) and asks to open an app, scroll or go
//! back. Anything else after the command word is not a command, and is typed as said.

use serde::{Deserialize, Serialize};

const MAX_APP_WORDS: usize = 5;

/// What a spoken command asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum VoiceCommand {
    /// Open the app with this name; the person confirms first.
    Open {
        app: String,
    },
    ScrollDown,
    ScrollUp,
    GoBack,
}

fn fold(word: &str) -> String {
    word.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn split(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-')
        .filter(|word| !word.is_empty())
        .collect()
}

const OPEN: &[&str] = &["open", "launch", "abrir", "abra", "abre"];
const SCROLL_DOWN: &[&[&str]] = &[
    &["scroll", "down"],
    &["rolar", "para", "baixo"],
    &["role", "para", "baixo"],
    &["descer"],
];
const SCROLL_UP: &[&[&str]] = &[
    &["scroll", "up"],
    &["rolar", "para", "cima"],
    &["role", "para", "cima"],
    &["subir"],
];
const GO_BACK: &[&[&str]] = &[&["go", "back"], &["back"], &["voltar"], &["volte"]];

/// The command `text` says after `word` ("command" and "comando" when `None` or empty), or `None`
/// when it is not one.
pub fn parse_voice_command(text: &str, word: Option<&str>) -> Option<VoiceCommand> {
    let words = split(text);
    let keys: Vec<String> = words.iter().map(|word| fold(word)).collect();
    let trigger: Vec<String> = word
        .map(split)
        .filter(|trigger| !trigger.is_empty())
        .map(|trigger| trigger.iter().map(|word| fold(word)).collect())
        .unwrap_or_default();
    let rest: &[String] = if trigger.is_empty() {
        match keys.first().map(String::as_str) {
            Some("command" | "comando") => &keys[1..],
            _ => return None,
        }
    } else if keys.starts_with(&trigger) {
        &keys[trigger.len()..]
    } else {
        return None;
    };
    let offset = keys.len() - rest.len();
    let is = |phrases: &[&[&str]]| phrases.iter().any(|phrase| rest == *phrase);
    if is(SCROLL_DOWN) {
        return Some(VoiceCommand::ScrollDown);
    }
    if is(SCROLL_UP) {
        return Some(VoiceCommand::ScrollUp);
    }
    if is(GO_BACK) {
        return Some(VoiceCommand::GoBack);
    }
    let verb = rest.first()?;
    let app = &words[offset + 1..];
    if OPEN.contains(&verb.as_str()) && !app.is_empty() && app.len() <= MAX_APP_WORDS {
        return Some(VoiceCommand::Open { app: app.join(" ") });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_need_the_command_word_first() {
        assert_eq!(
            parse_voice_command("Command, open Visual Studio Code.", None),
            Some(VoiceCommand::Open {
                app: "Visual Studio Code".into()
            })
        );
        assert_eq!(parse_voice_command("open Firefox", None), None);
        assert_eq!(
            parse_voice_command("Comando: rolar para baixo", None),
            Some(VoiceCommand::ScrollDown)
        );
        assert_eq!(
            parse_voice_command("Computer go back", Some("computer")),
            Some(VoiceCommand::GoBack)
        );
        assert_eq!(
            parse_voice_command("command go back", Some("computer")),
            None
        );
    }

    #[test]
    fn anything_else_is_typed() {
        assert_eq!(
            parse_voice_command("command line tools are great", None),
            None
        );
        assert_eq!(parse_voice_command("command open", None), None);
        assert_eq!(parse_voice_command("comando subir agora", None), None);
    }
}
