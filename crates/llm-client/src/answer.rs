use crate::private::Restorer;
use crate::reply::Part;
use crate::{Error, Event};

/// Turns the parts of a reply into what the caller sees.
pub struct Answer {
    thoughts: Thoughts,
    hidden: Option<Restorer>,
    blank: bool,
}

impl Answer {
    pub fn new(hidden: Option<Restorer>) -> Self {
        Self {
            thoughts: Thoughts::Unknown(String::new()),
            hidden,
            blank: true,
        }
    }

    pub fn push(&mut self, part: Part) -> Event {
        let Part::Text(text) = part else {
            return Event::Thinking;
        };
        let mut text = self.thoughts.leave_out(&text);
        if let Some(hidden) = &mut self.hidden {
            text = hidden.push(&text);
        }
        self.event(text).unwrap_or(Event::Thinking)
    }

    pub fn finish(&mut self) -> Vec<Result<Event, Error>> {
        let mut text = self.thoughts.finish();
        if let Some(hidden) = &mut self.hidden {
            text = hidden.push(&text) + &hidden.finish();
        }
        let mut last: Vec<_> = self.event(text).map(Ok).into_iter().collect();
        if self.blank {
            last.push(Err(Error::Empty));
        }
        last
    }

    fn event(&mut self, text: String) -> Option<Event> {
        self.blank &= text.trim().is_empty();
        (!text.is_empty()).then_some(Event::Text(text))
    }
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
    fn leave_out(&mut self, text: &str) -> String {
        match self {
            Self::Over => text.to_string(),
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
                    return self.leave_out(&rest);
                }
                if TAGS.iter().any(|(opening, _)| opening.starts_with(start)) {
                    return String::new();
                }
                self.finish()
            }
            Self::Inside { closing, held } => {
                held.push_str(text);
                if let Some(end) = held.find(*closing) {
                    let rest = held[end + closing.len()..].to_string();
                    *self = Self::Unknown(String::new());
                    return self.leave_out(&rest);
                }
                let keep = held.floor_char_boundary(held.len().saturating_sub(closing.len()));
                held.drain(..keep);
                String::new()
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
