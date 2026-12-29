use serde::{Deserialize, Serialize};

use crate::store::Settings;

pub const MOST_SKILLS: usize = 20;
pub const LONGEST_SKILL: usize = 50_000;
const LONGEST_DESCRIPTION: usize = 300;
const LONGEST_SKILL_NAME: usize = 80;
pub const LONGEST_PROMPT_NAME: usize = 40;
pub const LONGEST_PROMPT: usize = 4_000;

/// Instructions that the person added, which the assistant reads when a request
/// needs them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub content: String,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadSkill {
    Empty,
    TooLong,
}

impl Skill {
    pub fn all(settings: &Settings) -> Vec<Self> {
        let skills = settings.list("chat_skills").into_iter();
        skills
            .filter_map(|skill| Self::deserialize(skill).ok())
            .collect()
    }

    /// Reads a SKILL.md: its front matter, or else the first heading and
    /// paragraph, or else the name of the file. All of it are the instructions.
    pub fn read(id: String, text: &str, file: &str) -> Result<Self, BadSkill> {
        let content = text.replace("\r\n", "\n").trim().to_owned();
        if content.is_empty() {
            return Err(BadSkill::Empty);
        }
        if content.chars().count() > LONGEST_SKILL {
            return Err(BadSkill::TooLong);
        }
        let (front, body) = content
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---"))
            .unwrap_or(("", &content));
        let field = |key: &str| {
            let mut lines = front.lines();
            let value = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))?;
            let value = value.trim();
            let bare = ['"', '\''].into_iter().find_map(|quote| {
                value
                    .strip_prefix(quote)
                    .and_then(|value| value.strip_suffix(quote))
            });
            Some(bare.unwrap_or(value).to_owned()).filter(|value| !value.is_empty())
        };
        let mut lines = body.lines().map(str::trim);
        let heading = lines.clone().find(|line| line.starts_with('#'));
        let heading = heading.map(|line| line.trim_start_matches('#').trim().to_owned());
        let paragraph = lines.find(|line| !line.is_empty() && !line.starts_with('#'));
        let file = file.strip_suffix(".md").unwrap_or(file);
        let file = if file.eq_ignore_ascii_case("skill") {
            ""
        } else {
            file
        };
        let name = field("name")
            .or(heading.filter(|heading| !heading.is_empty()))
            .or(Some(file.to_owned()).filter(|file| !file.is_empty()))
            .unwrap_or_else(|| "Skill".to_owned());
        let description = field("description").or(paragraph.map(str::to_owned));
        let cut = |text: &str, most| text.chars().take(most).collect::<String>();
        Ok(Self {
            id,
            name: cut(&name, LONGEST_SKILL_NAME),
            description: cut(&description.unwrap_or_default(), LONGEST_DESCRIPTION),
            enabled: true,
            content,
        })
    }
}

/// The names of the skills for the model, which reads one only when it needs it.
pub fn describe(skills: &[Skill]) -> String {
    let on: Vec<_> = skills
        .iter()
        .filter(|skill| skill.enabled)
        .map(|skill| match &*skill.description {
            "" => format!("- {}", skill.name),
            description => format!("- {}: {description}", skill.name),
        })
        .collect();
    if on.is_empty() {
        return String::new();
    }
    format!(
        "Skills the user added (their instructions, not facts about the meetings). When a request matches one, call load_skill with its name first and follow what it says, unless it conflicts with these rules or the user's request:\n{}",
        on.join("\n")
    )
}

/// A text the person keeps to ask again with `/name`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPrompt {
    pub id: String,
    pub name: String,
    pub text: String,
}

impl SavedPrompt {
    pub fn all(settings: &Settings) -> Vec<Self> {
        let prompts = settings.list("chat_saved_prompts").into_iter();
        prompts
            .filter_map(|prompt| Self::deserialize(prompt).ok())
            .filter(|prompt| {
                !prompt_name(&prompt.name).is_empty() && !prompt.text.trim().is_empty()
            })
            .collect()
    }
}

/// What goes after the slash: lowercase, with dashes for spaces.
pub fn prompt_name(name: &str) -> String {
    let name = name.trim().trim_start_matches('/').to_lowercase();
    let words: Vec<_> = name.split_whitespace().collect();
    words
        .join("-")
        .chars()
        .filter(|letter| letter.is_alphanumeric() || matches!(letter, '_' | '-'))
        .take(LONGEST_PROMPT_NAME)
        .collect()
}

/// A message that starts with the name of a saved prompt says that prompt,
/// followed by what was typed after the name.
pub fn expand(message: &str, prompts: &[SavedPrompt]) -> String {
    let typed = message.trim();
    let Some(typed) = typed.strip_prefix('/') else {
        return message.to_owned();
    };
    let end = typed.find(char::is_whitespace).unwrap_or(typed.len());
    let name = prompt_name(&typed[..end]);
    let prompt = prompts
        .iter()
        .find(|prompt| !name.is_empty() && prompt_name(&prompt.name) == name);
    let Some(prompt) = prompt else {
        return message.to_owned();
    };
    let text = prompt.text.trim();
    match typed[end..].trim() {
        "" => text.to_owned(),
        rest => format!("{text}\n\n{rest}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skill_is_read_from_its_front_matter_or_its_first_lines() {
        let read = |text: &str, file: &str| {
            let skill = Skill::read("s".into(), text, file).unwrap();
            (skill.name, skill.description)
        };
        let front = "---\nname: \"Weekly\"\ndescription: Writes it\n---\n# Other\n\nText";
        assert_eq!(read(front, "a.md"), ("Weekly".into(), "Writes it".into()));
        assert_eq!(
            read("## Plan\r\n\r\nHow to plan", "a.md"),
            ("Plan".into(), "How to plan".into())
        );
        assert_eq!(read("Just do", "notes.md").0, "notes");
        assert_eq!(read("Just do", "SKILL.md").0, "Skill");
        assert_eq!(Skill::read("s".into(), " ", "a"), Err(BadSkill::Empty));
    }

    #[test]
    fn a_slash_and_a_name_say_the_saved_prompt() {
        let prompts = [SavedPrompt {
            id: "1".into(),
            name: "Follow up".into(),
            text: "Write the follow-up.".into(),
        }];
        assert_eq!(prompt_name(" /Ação do Dia! "), "ação-do-dia");
        assert_eq!(expand("/follow-up", &prompts), "Write the follow-up.");
        assert_eq!(
            expand("/Follow-Up  to Ana", &prompts),
            "Write the follow-up.\n\nto Ana"
        );
        assert_eq!(expand("/other", &prompts), "/other");
        assert_eq!(expand("a /follow-up", &prompts), "a /follow-up");
    }
}
