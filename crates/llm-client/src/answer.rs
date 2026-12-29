use crate::Turn;
use crate::private::Restorer;
use crate::reply::Part;

/// Turns the parts of a reply into what the caller sees.
pub struct Answer {
    thoughts: Thoughts,
    text: Option<Restorer>,
    thought: Option<Restorer>,
}

impl Answer {
    pub fn new(hidden: Option<Restorer>) -> Self {
        Self {
            thoughts: Thoughts::Unknown(String::new()),
            thought: hidden.clone(),
            text: hidden,
        }
    }

    /// Never empty: something came, even if there is nothing to show.
    pub fn push(&mut self, part: Part) -> Vec<Turn> {
        let mut turns = Vec::new();
        match part {
            Part::Waiting | Part::Done => {}
            Part::Thought(thought) => {
                let thought = restore(&mut self.thought, thought);
                turns.extend(some(thought).map(Turn::Thought));
            }
            Part::ThoughtOver(kept) => {
                turns.extend(finish(&mut self.thought).map(Turn::Thought));
                turns.push(Turn::ThoughtOver(kept));
            }
            Part::Text(text) => {
                let (thought, text) = self.thoughts.take_out(&text);
                let thought = restore(&mut self.thought, thought);
                let text = restore(&mut self.text, text);
                turns.extend(some(thought).map(Turn::Thought));
                turns.extend(some(text).map(Turn::Text));
            }
            Part::Call(mut call) => {
                turns.extend(self.last_text());
                if let Some(hidden) = &self.text {
                    hidden.restore_json(&mut call.input);
                }
                turns.push(Turn::Call(call));
            }
        }
        if turns.is_empty() {
            turns.push(Turn::Waiting);
        }
        turns
    }

    pub fn finish(&mut self) -> Vec<Turn> {
        let thought = finish(&mut self.thought).map(Turn::Thought);
        thought.into_iter().chain(self.last_text()).collect()
    }

    fn last_text(&mut self) -> Option<Turn> {
        let held = restore(&mut self.text, self.thoughts.finish());
        some(held + &finish(&mut self.text).unwrap_or_default()).map(Turn::Text)
    }
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn restore(hidden: &mut Option<Restorer>, text: String) -> String {
    match hidden {
        Some(hidden) => hidden.push(&text),
        None => text,
    }
}

fn finish(hidden: &mut Option<Restorer>) -> Option<String> {
    some(hidden.as_mut()?.finish())
}

const TAGS: [(&str, &str); 2] = [("<think>", "</think>"), ("<thinking>", "</thinking>")];

/// Where an answer is in the thoughts that some models write before it, between tags.
enum Thoughts {
    /// So far it is the start of a tag, or nothing.
    Unknown(String),
    Inside {
        closing: &'static str,
        held: String,
    },
    Over,
}

impl Thoughts {
    /// What of the text is a thought, and what isn't.
    fn take_out(&mut self, text: &str) -> (String, String) {
        match self {
            Self::Over => (String::new(), text.to_string()),
            Self::Unknown(held) => {
                held.push_str(text);
                let start = held.trim_start();
                let tag = TAGS
                    .iter()
                    .find_map(|(opening, closing)| Some((*closing, start.strip_prefix(opening)?)));
                if let Some((closing, rest)) = tag {
                    let rest = rest.to_string();
                    *self = Self::Inside {
                        closing,
                        held: String::new(),
                    };
                    return self.take_out(&rest);
                }
                if TAGS.iter().any(|(opening, _)| opening.starts_with(start)) {
                    return Default::default();
                }
                (String::new(), self.finish())
            }
            Self::Inside { closing, held } => {
                held.push_str(text);
                if let Some(end) = held.find(*closing) {
                    let rest = held[end + closing.len()..].to_string();
                    held.truncate(end);
                    let thought = std::mem::take(held);
                    *self = Self::Unknown(String::new());
                    let (more, text) = self.take_out(&rest);
                    return (thought + &more, text);
                }
                let keep = held.floor_char_boundary(held.len().saturating_sub(closing.len()));
                (held.drain(..keep).collect(), String::new())
            }
        }
    }

    /// The text it held back, now that no more comes.
    fn finish(&mut self) -> String {
        match std::mem::replace(self, Self::Over) {
            Self::Unknown(held) => held.trim_start().to_string(),
            Self::Inside { .. } | Self::Over => String::new(),
        }
    }
}
