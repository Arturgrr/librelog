//! Typing a dictation's words while they are spoken into an editor that draws its own text, such
//! as Google Docs, and shows none of it to accessibility. Nothing can be read back, so what was
//! typed is remembered, corrected with Backspace, and left alone for good once anything else may
//! have changed the document. The keys themselves are the caller's.

/// How a request to press keys went. Nothing was pressed unless it is `Done`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Done,
    /// A modifier key came down again since [`Canvas::released`].
    Held,
    Refused,
}

/// The editor that has focus, as the platform's keyboard reaches it.
pub trait Canvas {
    /// Whether no modifier key is held, as the dictation shortcut's are while it records. With
    /// `wait`, they get a moment to come up.
    fn released(&mut self, wait: bool) -> bool;
    /// Whether the window typed into still has focus and nobody typed or clicked since. Asked
    /// after [`Canvas::released`], whose wait leaves time for either.
    fn untouched(&mut self) -> bool;
    /// Whether the keyboard has the keys for `text`.
    fn can_type(&mut self, _text: &str) -> bool {
        true
    }
    /// Presses Backspace `erase` times, then types `text`. Never waits for a modifier key: someone
    /// may type meanwhile, and Backspace would take out their words.
    fn retype(&mut self, erase: usize, text: &str) -> Pressed;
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
        let released = canvas.released(false);
        if !canvas.untouched() {
            self.stopped = true;
            return false;
        }
        let (erase, insert) = edit(&self.typed, words);
        if !released
            || words.chars().count() > MAX_TYPED
            || !erases_evenly(words)
            || editors_rewrite(words)
            || !canvas.can_type(insert)
        {
            return true;
        }
        match press(canvas, false, erase, insert) {
            Pressed::Done => self.typed = words.to_owned(),
            Pressed::Held => {}
            Pressed::Refused => self.stopped = true,
        }
        !self.stopped
    }

    /// Replaces what was typed with the finished `text`, or takes it out with `None`. A text of
    /// several lines is left to the usual insertion, since each editor breaks lines with a key of
    /// its own, and so is one the keyboard has no keys for.
    pub fn finish(self, canvas: &mut impl Canvas, text: Option<&str>) -> Ended {
        let wanted = text.unwrap_or_default();
        if self.typed.is_empty() {
            return Ended::Rest(wanted.to_owned());
        }
        if !self.stopped && canvas.released(true) && canvas.untouched() {
            let whole =
                wanted.contains(['\n', '\r']) || !canvas.can_type(edit(&self.typed, wanted).1);
            let (erase, insert) = edit(&self.typed, if whole { "" } else { wanted });
            if (erase == 0 && insert.is_empty())
                || press(canvas, true, erase, insert) == Pressed::Done
            {
                return if whole || text.is_none() {
                    Ended::Rest(wanted.to_owned())
                } else {
                    Ended::Placed
                };
            }
        }
        Ended::Rest(rest(&self.typed, wanted).to_owned())
    }
}

/// How many times the keys are tried while a modifier key comes down again.
const TRIES: usize = 3;

/// Presses the keys of an edit right after [`Canvas::untouched`] said yes, and asks again after
/// each wait for a modifier key.
fn press(canvas: &mut impl Canvas, wait: bool, erase: usize, insert: &str) -> Pressed {
    for _ in 1..TRIES {
        match canvas.retype(erase, insert) {
            Pressed::Held => {}
            pressed => return pressed,
        }
        let released = canvas.released(wait);
        if !canvas.untouched() {
            return Pressed::Refused;
        }
        if !released {
            return Pressed::Held;
        }
    }
    canvas.retype(erase, insert)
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
/// with marks of their own, characters that don't show, or the scripts that build syllables from
/// several characters.
fn erases_evenly(text: &str) -> bool {
    !text.chars().any(|c| {
        c.is_control()
            || matches!(c,
                '\u{00AD}'
                    | '\u{0300}'..='\u{036F}'
                    | '\u{0483}'..='\u{0489}'
                    | '\u{0591}'..='\u{05C7}'
                    | '\u{0610}'..='\u{061C}'
                    | '\u{064B}'..='\u{065F}'
                    | '\u{0670}'
                    | '\u{06D6}'..='\u{06ED}'
                    | '\u{0700}'..='\u{109F}'
                    | '\u{1100}'..='\u{11FF}'
                    | '\u{1700}'..='\u{1CFF}'
                    | '\u{1DC0}'..='\u{1DFF}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}'
                    | '\u{20D0}'..='\u{20FF}'
                    | '\u{3099}'..='\u{309A}'
                    | '\u{A800}'..='\u{ABFF}'
                    | '\u{FE00}'..='\u{FE0F}'
                    | '\u{FE20}'..='\u{FE2F}'
                    | '\u{FEFF}'
                    | '\u{11000}'..='\u{11FFF}'
                    | '\u{1F1E6}'..='\u{1F1FF}'
                    | '\u{1F3FB}'..='\u{1F3FF}'
                    | '\u{E0000}'..='\u{E01EF}')
    })
}

/// What editors turn into something shorter as it is typed: arrows, dashes, ellipses, symbols.
const REWRITTEN: &[&str] = &[
    "--", "...", "->", "<-", "=>", "<=", "(c)", "(r)", "(tm)", ":)", ":(", ":-",
];
const FRACTIONS: &[&str] = &["1/2", "1/4", "3/4"];

/// Whether an editor's own autocorrect may change how many characters `text` takes, or open a menu
/// that takes the keys: Backspace would then erase too much or too little.
fn editors_rewrite(text: &str) -> bool {
    let lower = text.to_lowercase();
    let mut words = lower.split_whitespace();
    let starts_list = words.clone().next().is_some_and(|first| {
        matches!(first, "-" | "*" | "+" | ">" | "[]")
            || first.chars().all(|c| c == '#')
            || first.strip_suffix(['.', ')']).is_some_and(|mark| {
                !mark.is_empty()
                    && (mark.chars().all(|c| c.is_ascii_digit())
                        || (mark.len() == 1 && mark.as_bytes()[0].is_ascii_alphabetic()))
            })
    });
    starts_list
        || REWRITTEN.iter().any(|mark| lower.contains(mark))
        || words.any(|word| {
            word.starts_with(['@', '/', ':'])
                || FRACTIONS.contains(&word.trim_end_matches(['.', ',', ';', '?', '!']))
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

/// A web address, taken apart as far as recognizing an editor needs.
struct Page<'a> {
    host: &'a str,
    /// In lower case, as the ids in it don't matter here.
    path: String,
    query: &'a str,
}

impl<'a> Page<'a> {
    fn parse(url: &'a str) -> Option<Self> {
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))?;
        let rest = rest.split('#').next().unwrap_or_default();
        let (address, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (host, path) = address.split_once('/').unwrap_or((address, ""));
        Some(Self {
            host: host.split(':').next().unwrap_or_default(),
            path: path.to_lowercase(),
            query,
        })
    }

    fn on(&self, domain: &str) -> bool {
        self.host == domain
            || self
                .host
                .strip_suffix(domain)
                .is_some_and(|rest| rest.ends_with('.'))
    }

    fn parameter(&self, name: &str) -> Option<String> {
        self.query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.to_lowercase())
    }
}

/// An editor that draws its own text, or hides it from accessibility.
struct CanvasEditor {
    page: fn(&Page) -> bool,
    /// How its windows' titles end, before the browser's own name, in the languages known.
    titles: &'static [&'static str],
}

/// Only word processors, where the caret is always in text and Backspace takes out the character
/// before it. Left out on purpose, because there Backspace may take out something else:
///
/// - Google Sheets, Excel and other spreadsheets: a cell completes itself from its column as one
///   types, and the first Backspace only drops the completion.
/// - Google Slides, PowerPoint, Figma, Canva, Miro: with no caret in a text, letters do nothing and
///   Backspace deletes the slide or shape selected, and nothing tells the two apart from outside.
/// - Collabora Online and Canva Docs: their address is the same for documents and for the above.
const EDITORS: &[CanvasEditor] = &[
    // Google Docs, while the document is edited.
    CanvasEditor {
        page: |page| {
            page.host == "docs.google.com"
                && page.path.starts_with("document/")
                && page.path.trim_end_matches('/').ends_with("/edit")
        },
        titles: &[
            " - Google Docs",
            " - Documentos Google",
            " - Documentos de Google",
            " - Documenti Google",
        ],
    },
    // Word on the web, by the frame it runs in, where accessibility tells it.
    CanvasEditor {
        page: |page| {
            page.on("officeapps.live.com")
                && page.host.contains("word-edit.")
                && page.path.starts_with("we/")
        },
        titles: &[],
    },
    // Word on the web, by the page around that frame.
    CanvasEditor {
        page: |page| {
            (page.on("sharepoint.com") || page.host == "onedrive.live.com")
                && page.path.ends_with("_layouts/15/doc.aspx")
                && page
                    .parameter("file")
                    .is_some_and(|file| file.ends_with(".docx"))
                && page
                    .parameter("action")
                    .is_none_or(|action| action.starts_with("edit") || action == "default")
        },
        titles: &[],
    },
    CanvasEditor {
        page: |page| page.host == "word.cloud.microsoft" && page.path.starts_with("open/"),
        titles: &[],
    },
    // Zoho Writer, in each of its regions.
    CanvasEditor {
        page: |page| page.host.starts_with("writer.zoho.") && page.path.starts_with("writer/open/"),
        titles: &[],
    },
    // ONLYOFFICE's document editor, on any server that hosts it.
    CanvasEditor {
        page: |page| page.path.contains("web-apps/apps/documenteditor/main/"),
        titles: &[],
    },
];

/// Whether an editor of [`EDITORS`] has focus, by its page's address; when the browser doesn't tell
/// it, by its window's title.
pub fn is_canvas_editor(page_url: Option<&str>, title: Option<&str>) -> bool {
    if let Some(url) = page_url {
        return Page::parse(url).is_some_and(|page| EDITORS.iter().any(|one| (one.page)(&page)));
    }
    title.is_some_and(|title| {
        EDITORS
            .iter()
            .flat_map(|editor| editor.titles)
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
        /// Someone types while the modifiers are waited for.
        touched_meanwhile: bool,
        no_key_for: Option<char>,
        /// How many more times a modifier key is down again as the keys are pressed.
        held_again: usize,
        /// Someone types while that one is waited for.
        touched_when_held: bool,
        erased: usize,
    }

    impl Canvas for Document {
        fn released(&mut self, wait: bool) -> bool {
            self.touched |= wait && self.touched_meanwhile;
            wait || !self.held
        }

        fn untouched(&mut self) -> bool {
            !self.touched
        }

        fn can_type(&mut self, text: &str) -> bool {
            self.no_key_for
                .is_none_or(|missing| !text.contains(missing))
        }

        fn retype(&mut self, erase: usize, text: &str) -> Pressed {
            if self.held_again > 0 {
                self.held_again -= 1;
                self.touched |= self.touched_when_held;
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

    /// The wait for the shortcut's keys used to come after the check, so Backspace could reach
    /// whatever the person had moved on to by then.
    #[test]
    fn nothing_is_erased_when_someone_types_while_the_shortcut_comes_up() {
        let mut document = document();
        let mut live = LiveCanvas::default();
        assert!(live.show(&mut document, "the build"));
        document.touched_meanwhile = true;
        assert_eq!(
            live.finish(&mut document, Some("The build is green.")),
            Ended::Rest(" is green.".into())
        );
        assert_eq!(document.erased, 0);
    }

    #[test]
    fn a_modifier_down_again_is_waited_for_but_not_over_what_someone_types_meanwhile() {
        let mut document = document();
        let mut live = LiveCanvas::default();
        assert!(live.show(&mut document, "the bild"));
        document.held_again = 2;
        assert!(live.show(&mut document, "the build"));
        assert_eq!(document.text, "Dear team, the build");
        // Still held: the words wait for the next ones.
        document.held_again = 3;
        assert!(live.show(&mut document, "the build is"));
        assert_eq!(document.text, "Dear team, the build");

        let erased = document.erased;
        document.held_again = 1;
        document.touched_when_held = true;
        assert_eq!(
            live.finish(&mut document, Some("The build is green.")),
            Ended::Rest(" is green.".into())
        );
        assert_eq!(document.erased, erased);
    }

    #[test]
    fn a_text_the_keyboard_has_no_keys_for_is_left_whole_to_the_usual_insertion() {
        let mut document = Document {
            no_key_for: Some('ж'),
            ..document()
        };
        let mut live = LiveCanvas::default();
        assert!(live.show(&mut document, "hello"));
        assert!(live.show(&mut document, "hello ж"));
        assert_eq!(document.text, "Dear team, hello");
        assert_eq!(
            live.finish(&mut document, Some("Hello ж.")),
            Ended::Rest("Hello ж.".into())
        );
        assert_eq!(document.text, "Dear team, ");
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
        for rewritten in [
            "1. hello",
            "- hello",
            "hello (c)",
            "hello -- you",
            "hello @ana",
        ] {
            assert!(live.show(&mut document, rewritten));
        }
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
    fn only_word_processors_being_edited_are_typed_into() {
        for url in [
            "https://docs.google.com/document/d/1a/edit?tab=t.0",
            "https://docs.google.com/document/u/1/d/1a/edit",
            "https://ukc-word-edit.officeapps.live.com/we/wordeditorframe.aspx?ui=pt-BR",
            "https://acme.sharepoint.com/sites/x/_layouts/15/Doc.aspx?sourcedoc=%7B1%7D&file=Plan%20A.docx&action=default",
            "https://word.cloud.microsoft/open/onedrive/?docId=1",
            "https://writer.zoho.eu/writer/open/abc1",
            "https://office.acme.org:8443/8.2/web-apps/apps/documenteditor/main/index.html?lang=en",
        ] {
            assert!(is_canvas_editor(Some(url), None), "{url}");
        }
        for url in [
            "https://docs.google.com/document/u/0/",
            "https://docs.google.com/document/d/1a/preview",
            "https://docs.google.com/forms/d/1a/edit",
            // Backspace there may erase a slide, a shape or the wrong character.
            "https://docs.google.com/spreadsheets/d/1a/edit#gid=0",
            "https://docs.google.com/presentation/d/1a/edit?slide=id.p",
            "https://acme.sharepoint.com/_layouts/15/Doc.aspx?file=Budget.xlsx&action=default",
            "https://acme.sharepoint.com/_layouts/15/Doc.aspx?file=Plan.docx&action=embedview",
            "https://www.figma.com/design/1a/Plan",
            "https://office.acme.org/web-apps/apps/spreadsheeteditor/main/index.html",
            "https://example.com/https://docs.google.com/document/d/1a/edit",
            "https://evilsharepoint.com/_layouts/15/Doc.aspx?file=a.docx",
        ] {
            assert!(
                !is_canvas_editor(Some(url), Some("Plan - Google Docs")),
                "{url}"
            );
        }
        for title in [
            "Plan - Google Docs",
            "Plano - Documentos Google - Google Chrome",
            "Plan - Google Docs — Mozilla Firefox",
        ] {
            assert!(is_canvas_editor(None, Some(title)), "{title}");
        }
        for title in [
            "How to use - Google Docs tips",
            "Budget - Google Sheets - Google Chrome",
        ] {
            assert!(!is_canvas_editor(None, Some(title)), "{title}");
        }
        assert!(!is_canvas_editor(None, None));
    }
}
