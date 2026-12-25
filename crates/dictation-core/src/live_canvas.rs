//! Typing a dictation's words while they are spoken into an editor that draws its own text, such
//! as Google Docs, and shows none of it to accessibility. Nothing can be read back, so what was
//! typed is remembered, corrected with Backspace, and left alone for good once anything else may
//! have changed the document. The keys themselves are the caller's.

/// How a request to press keys went. Nothing was pressed unless it is `Done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Done,
    /// A modifier key is held, as one of the dictation shortcut's while it records.
    Held,
    Refused,
}

/// The editor that has focus, as the platform's keyboard reaches it.
pub trait Canvas {
    /// Whether the window typed into still has focus and nobody typed or clicked since.
    fn untouched(&mut self) -> bool;
    /// Presses Backspace `erase` times, then types `text`. With `wait`, held modifiers get a
    /// moment to come up.
    fn retype(&mut self, erase: usize, text: &str, wait: bool) -> Pressed;
}

/// What a dictation's live typing leaves to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The finished text is in.
    Placed,
    /// This much of it still has to be inserted.
    Rest(String),
}

/// Past this, a wrong first word would take too many Backspaces to correct: what follows waits for
/// the finished text.
const MAX_TYPED: usize = 2_000;

/// The words one dictation has typed so far.
#[derive(Debug, Default)]
pub struct LiveCanvas {
    typed: String,
    stopped: bool,
}

impl LiveCanvas {
    /// Types `words`, all the dictation has said so far, in place of what it typed before. `false`
    /// once it can't type live any more.
    pub fn show(&mut self, canvas: &mut impl Canvas, words: &str) -> bool {
        if self.stopped {
            return false;
        }
        let words = words.trim_end();
        if words == self.typed {
            return true;
        }
        if !canvas.untouched() {
            self.stopped = true;
            return false;
        }
        if words.chars().count() > MAX_TYPED || !erases_evenly(words) {
            return true;
        }
        let (erase, insert) = edit(&self.typed, words);
        match canvas.retype(erase, insert, false) {
            Pressed::Done => self.typed = words.to_owned(),
            Pressed::Held => {}
            Pressed::Refused => self.stopped = true,
        }
        !self.stopped
    }

    /// Replaces what was typed with the finished `text`, or takes it out with `None`. A text of
    /// several lines is left to the usual insertion, since each editor breaks lines with a key of
    /// its own.
    pub fn finish(self, canvas: &mut impl Canvas, text: Option<&str>) -> Ended {
        let wanted = text.unwrap_or_default();
        if self.typed.is_empty() {
            return Ended::Rest(wanted.to_owned());
        }
        if !self.stopped && canvas.untouched() {
            let lines = wanted.contains(['\n', '\r']);
            let (erase, insert) = edit(&self.typed, if lines { "" } else { wanted });
            if (erase == 0 && insert.is_empty())
                || canvas.retype(erase, insert, true) == Pressed::Done
            {
                return if lines || text.is_none() {
                    Ended::Rest(wanted.to_owned())
                } else {
                    Ended::Placed
                };
            }
        }
        Ended::Rest(rest(&self.typed, wanted).to_owned())
    }
}

/// The edit from `typed` to `wanted`: how many characters to erase from the end, and the text to
/// type then.
fn edit<'a>(typed: &str, wanted: &'a str) -> (usize, &'a str) {
    let same = typed
        .chars()
        .zip(wanted.chars())
        .take_while(|(typed, wanted)| typed == wanted)
        .map(|(typed, _)| typed.len_utf8())
        .sum();
    (typed[same..].chars().count(), &wanted[same..])
}

/// Whether one Backspace takes out one character everywhere in `text`: not in joined emoji, letters
/// with marks of their own, or the scripts that build syllables from several characters.
fn erases_evenly(text: &str) -> bool {
    !text.chars().any(|c| {
        c.is_control()
            || matches!(c,
                '\u{0300}'..='\u{036F}'
                    | '\u{0591}'..='\u{05C7}'
                    | '\u{0610}'..='\u{061A}'
                    | '\u{064B}'..='\u{065F}'
                    | '\u{0900}'..='\u{109F}'
                    | '\u{1100}'..='\u{11FF}'
                    | '\u{1780}'..='\u{17FF}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{20D0}'..='\u{20FF}'
                    | '\u{3099}'..='\u{309A}'
                    | '\u{FE00}'..='\u{FE0F}'
                    | '\u{1F1E6}'..='\u{1F1FF}'
                    | '\u{1F3FB}'..='\u{1F3FF}'
                    | '\u{E0020}'..='\u{E007F}')
    })
}

/// How far from its place the last typed word is looked for in the finished text, which cleanup
/// may have made shorter or longer.
const DRIFT: usize = 3;

/// What `text` says after the words already `typed`, which stay as they are because the document
/// may have changed. Matches the last typed word near its place in `text`, else the one before it,
/// whose successor was still being heard; with neither, it goes by the number of words.
fn rest<'a>(typed: &str, text: &'a str) -> &'a str {
    let plain = |word: &str| -> String {
        word.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let said: Vec<String> = typed
        .split_whitespace()
        .map(plain)
        .filter(|word| !word.is_empty())
        .collect();
    // Each word of `text`, and where it ends.
    let words: Vec<(String, usize)> = text
        .split_whitespace()
        .map(|word| {
            let end = word.as_ptr() as usize - text.as_ptr() as usize + word.len();
            (plain(word), end)
        })
        .filter(|(word, _)| !word.is_empty())
        .collect();
    let place = |index: usize| {
        words
            .iter()
            .enumerate()
            .filter(|(at, (word, _))| at.abs_diff(index) <= DRIFT && *word == said[index])
            .min_by_key(|(at, _)| at.abs_diff(index))
            .map(|(_, (_, end))| *end)
    };
    let end = match said.len() {
        0 => 0,
        count => place(count - 1)
            .or_else(|| (count > 1).then(|| place(count - 2)).flatten())
            .or_else(|| words.get(count - 1).map(|(_, end)| *end))
            .unwrap_or(text.len()),
    };
    &text[end..]
}

/// The editors on Google Docs that draw their own text, by the page's address; when the browser
/// doesn't tell it, by the title their window ends with, before the browser's own name.
pub fn is_canvas_editor(page_url: Option<&str>, title: Option<&str>) -> bool {
    if let Some(url) = page_url {
        let Some(page) = url
            .strip_prefix("https://docs.google.com/")
            .map(|page| page.split(['?', '#']).next().unwrap_or_default())
        else {
            return false;
        };
        return ["document/", "spreadsheets/", "presentation/"]
            .iter()
            .any(|app| page.starts_with(app))
            && page.trim_end_matches('/').ends_with("/edit");
    }
    title.is_some_and(|title| {
        [" - Google Docs", " - Google Sheets", " - Google Slides"]
            .iter()
            .filter_map(|app| title.rfind(app).map(|at| &title[at + app.len()..]))
            .any(|after| after.is_empty() || after.starts_with(" - ") || after.starts_with(" — "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document with the caret at its end.
    #[derive(Default)]
    struct Document {
        text: String,
        touched: bool,
        held: bool,
        erased: usize,
    }

    impl Canvas for Document {
        fn untouched(&mut self) -> bool {
            !self.touched
        }

        fn retype(&mut self, erase: usize, text: &str, wait: bool) -> Pressed {
            if self.held && !wait {
                return Pressed::Held;
            }
            for _ in 0..erase {
                self.text.pop();
            }
            self.erased += erase;
            self.text.push_str(text);
            Pressed::Done
        }
    }

    fn document() -> Document {
        Document {
            text: "Dear team, ".into(),
            ..Document::default()
        }
    }

    #[test]
    fn only_what_changed_is_retyped_and_the_finished_text_takes_its_place() {
        let mut document = document();
        let mut live = LiveCanvas::default();
        for words in [
            "a reunião",
            "a reunião é ",
            "a reunião é as",
            "a reunião é às dez",
        ] {
            assert!(live.show(&mut document, words));
        }
        assert_eq!(document.text, "Dear team, a reunião é às dez");
        assert_eq!(document.erased, 2);
        assert_eq!(
            live.finish(&mut document, Some("a reunião é às 10h.")),
            Ended::Placed
        );
        assert_eq!(document.text, "Dear team, a reunião é às 10h.");
        assert_eq!(document.erased, 5);
    }

    #[test]
    fn a_cancelled_dictation_and_one_of_several_lines_leave_nothing_typed() {
        for (text, left) in [(None, ""), (Some("Hello.\nBye."), "Hello.\nBye.")] {
            let mut document = document();
            let mut live = LiveCanvas::default();
            live.show(&mut document, "hello bye");
            assert_eq!(live.finish(&mut document, text), Ended::Rest(left.into()));
            assert_eq!(document.text, "Dear team, ");
        }
    }

    /// Correcting after the person typed would erase their words, not the dictation's.
    #[test]
    fn nothing_is_erased_once_someone_typed_or_moved_on_and_only_the_rest_is_inserted() {
        let mut document = document();
        let mut live = LiveCanvas::default();
        assert!(live.show(&mut document, "the bild is gre"));
        document.touched = true;
        assert!(!live.show(&mut document, "the build is green"));
        document.touched = false;
        assert!(!live.show(&mut document, "the build is green and"));
        assert_eq!(
            live.finish(&mut document, Some("The build is green and tested.")),
            Ended::Rest(" green and tested.".into())
        );
        assert_eq!(document.text, "Dear team, the bild is gre");
        assert_eq!(document.erased, 0);
    }

    #[test]
    fn the_rest_is_found_by_the_last_words_typed_whatever_cleanup_did_before_them() {
        assert_eq!(
            rest("um so send it to Ana", "Send it to Ana today."),
            " today."
        );
        assert_eq!(rest("one two", "Uno dos tres"), " tres");
        assert_eq!(rest("send it", "Send it."), "");
        assert_eq!(rest("a b c d", "x"), "");
        assert_eq!(rest("...", "Hi there"), "Hi there");
    }

    #[test]
    fn words_wait_while_a_modifier_is_held_and_where_backspace_is_uncertain() {
        let mut document = Document {
            held: true,
            ..Document::default()
        };
        let mut live = LiveCanvas::default();
        assert!(live.show(&mut document, "hello"));
        assert_eq!(document.text, "");
        document.held = false;
        assert!(live.show(&mut document, "hello"));
        assert!(live.show(&mut document, "hello 👍🏽"));
        assert!(live.show(&mut document, "नमस्ते"));
        assert_eq!(document.text, "hello");
        assert!(live.show(&mut document, "hello there"));
        assert_eq!(document.text, "hello there");
        // Never typed at all: the usual insertion has it.
        assert_eq!(
            LiveCanvas::default().finish(&mut document, Some("Hi.")),
            Ended::Rest("Hi.".into())
        );
    }

    #[test]
    fn google_docs_sheets_and_slides_are_canvas_editors_while_they_are_edited() {
        for url in [
            "https://docs.google.com/document/d/1a/edit?tab=t.0",
            "https://docs.google.com/document/u/1/d/1a/edit",
            "https://docs.google.com/spreadsheets/d/1a/edit#gid=0",
            "https://docs.google.com/presentation/d/1a/edit?slide=id.p",
        ] {
            assert!(is_canvas_editor(Some(url), None), "{url}");
        }
        for url in [
            "https://docs.google.com/document/u/0/",
            "https://docs.google.com/document/d/1a/preview",
            "https://docs.google.com/forms/d/1a/edit",
            "https://example.com/https://docs.google.com/document/d/1a/edit",
        ] {
            assert!(
                !is_canvas_editor(Some(url), Some("Plan - Google Docs")),
                "{url}"
            );
        }
        for title in [
            "Plan - Google Docs",
            "Budget - Google Sheets - Google Chrome",
            "Pitch - Google Slides — Mozilla Firefox",
        ] {
            assert!(is_canvas_editor(None, Some(title)), "{title}");
        }
        assert!(!is_canvas_editor(
            None,
            Some("How to use - Google Docs tips")
        ));
        assert!(!is_canvas_editor(None, None));
    }
}
