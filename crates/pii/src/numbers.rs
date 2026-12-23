//! Runs of numbers in a text, written in digits or in Portuguese and English words, joined by
//! spaces, commas, dashes and the like.

/// One written number of a run: "4111", "vinte e três", "double five".
#[derive(Debug, Clone)]
pub struct Piece {
    pub start: usize,
    pub end: usize,
    pub digits: String,
    pub words: bool,
    /// What stands between this piece and the one before it.
    pub gap: String,
}

#[derive(Debug, Clone)]
pub struct Run {
    pub pieces: Vec<Piece>,
    /// A `+` right before it, as in an international phone number.
    pub plus: bool,
}

struct Token<'a> {
    start: usize,
    end: usize,
    text: &'a str,
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices() {
        match (c.is_alphanumeric() || c == '_', start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                tokens.push(Token {
                    start: from,
                    end: at,
                    text: &text[from..at],
                });
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        tokens.push(Token {
            start: from,
            end: text.len(),
            text: &text[from..],
        });
    }
    tokens
}

pub(crate) fn unit(word: &str) -> Option<u32> {
    Some(match word {
        "zero" | "oh" => 0,
        "um" | "uma" | "one" => 1,
        "dois" | "duas" | "two" => 2,
        "três" | "tres" | "three" => 3,
        "quatro" | "four" => 4,
        "cinco" | "five" => 5,
        "seis" | "six" | "meia" => 6,
        "sete" | "seven" => 7,
        "oito" | "eight" => 8,
        "nove" | "nine" => 9,
        _ => return None,
    })
}

fn teen(word: &str) -> Option<u32> {
    Some(match word {
        "dez" | "ten" => 10,
        "onze" | "eleven" => 11,
        "doze" | "twelve" => 12,
        "treze" | "thirteen" => 13,
        "quatorze" | "catorze" | "fourteen" => 14,
        "quinze" | "fifteen" => 15,
        "dezesseis" | "dezasseis" | "sixteen" => 16,
        "dezessete" | "dezassete" | "seventeen" => 17,
        "dezoito" | "eighteen" => 18,
        "dezenove" | "dezanove" | "nineteen" => 19,
        _ => return None,
    })
}

/// The tens a word names, and whether it is English, where a unit follows without "e".
fn ten(word: &str) -> Option<(u32, bool)> {
    Some(match word {
        "vinte" => (20, false),
        "trinta" => (30, false),
        "quarenta" => (40, false),
        "cinquenta" | "cinqüenta" => (50, false),
        "sessenta" => (60, false),
        "setenta" => (70, false),
        "oitenta" => (80, false),
        "noventa" => (90, false),
        "twenty" => (20, true),
        "thirty" => (30, true),
        "forty" | "fourty" => (40, true),
        "fifty" => (50, true),
        "sixty" => (60, true),
        "seventy" => (70, true),
        "eighty" => (80, true),
        "ninety" => (90, true),
        _ => return None,
    })
}

fn hundred(word: &str) -> Option<u32> {
    Some(match word {
        "cem" | "cento" => 100,
        "duzentos" | "duzentas" => 200,
        "trezentos" | "trezentas" => 300,
        "quatrocentos" | "quatrocentas" => 400,
        "quinhentos" | "quinhentas" => 500,
        "seiscentos" | "seiscentas" => 600,
        "setecentos" | "setecentas" => 700,
        "oitocentos" | "oitocentas" => 800,
        "novecentos" | "novecentas" => 900,
        _ => return None,
    })
}

/// The digits said by the words starting at `at`, and how many words they take.
fn spoken(words: &[String], at: usize) -> Option<(String, usize)> {
    let word = |offset: usize| words.get(at + offset).map_or("", String::as_str);
    let below_hundred = |offset: usize| -> Option<(u32, usize)> {
        let first = word(offset);
        if let Some(value) = unit(first).or_else(|| teen(first)) {
            return Some((value, 1));
        }
        let (tens, english) = ten(first)?;
        let nonzero = |value: &u32| *value > 0;
        if english && let Some(one) = unit(word(offset + 1)).filter(nonzero) {
            return Some((tens + one, 2));
        }
        if word(offset + 1) == "e"
            && let Some(one) = unit(word(offset + 2)).filter(nonzero)
        {
            return Some((tens + one, 3));
        }
        Some((tens, 1))
    };

    let times = match word(0) {
        "double" => 2,
        "triple" => 3,
        _ => 0,
    };
    if times > 0 {
        let digit = unit(word(1)).map(|digit| digit.to_string()).or_else(|| {
            let next = word(1);
            (next.len() == 1 && next.as_bytes()[0].is_ascii_digit()).then(|| next.to_string())
        })?;
        return Some((digit.repeat(times), 2));
    }
    if let Some(hundreds) = hundred(word(0)) {
        if word(1) == "e"
            && let Some((rest, used)) = below_hundred(2)
        {
            return Some(((hundreds + rest).to_string(), used + 2));
        }
        return Some((hundreds.to_string(), 1));
    }
    if word(1) == "hundred"
        && let Some(hundreds) = unit(word(0)).filter(|value| *value > 0)
    {
        let and = usize::from(word(2) == "and");
        if let Some((rest, used)) = below_hundred(2 + and) {
            return Some(((hundreds * 100 + rest).to_string(), used + 2 + and));
        }
        return Some(((hundreds * 100).to_string(), 2));
    }
    below_hundred(0).map(|(value, used)| (value.to_string(), used))
}

fn separator_word(word: &str) -> bool {
    matches!(
        word,
        "traço"
            | "traco"
            | "hífen"
            | "hifen"
            | "ponto"
            | "barra"
            | "dash"
            | "hyphen"
            | "dot"
            | "slash"
            | "point"
    )
}

/// Whether the text between two numbers can stand inside one longer number.
fn joins(gap: &str) -> bool {
    let marks = gap.chars().filter(|c| !c.is_whitespace()).count();
    marks <= 2
        && gap.chars().count() <= 5
        && gap.matches('\n').count() <= 1
        && gap.chars().all(|c| {
            c.is_whitespace() || matches!(c, '.' | ',' | '-' | '–' | '—' | '/' | '(' | ')')
        })
}

pub fn runs(text: &str) -> Vec<Run> {
    let tokens = tokens(text);
    let words: Vec<String> = tokens
        .iter()
        .map(|token| token.text.to_lowercase())
        .collect();
    let mut runs: Vec<Run> = Vec::new();
    let mut run: Vec<Piece> = Vec::new();
    let mut plus = false;
    let mut at = 0;
    let mut finish = |run: &mut Vec<Piece>, plus: bool| {
        if !run.is_empty() {
            runs.push(Run {
                pieces: std::mem::take(run),
                plus,
            });
        }
    };
    while at < tokens.len() {
        let token = &tokens[at];
        let written = token.text.bytes().all(|b| b.is_ascii_digit());
        // The words of one number must follow each other on spaces, or a dash in English.
        let piece = if written {
            Some((token.text.to_string(), 1))
        } else {
            spoken(&words, at).filter(|(_, used)| {
                (at + 1..at + used).all(|next| {
                    let gap = &text[tokens[next - 1].end..tokens[next].start];
                    gap.trim().is_empty() || gap == "-"
                })
            })
        };
        let Some((digits, used)) = piece else {
            // A separator said aloud holds the run open when a number follows it.
            let next_is_number = tokens.get(at + 1).is_some_and(|next| {
                next.text.bytes().all(|b| b.is_ascii_digit()) || spoken(&words, at + 1).is_some()
            });
            if run.is_empty()
                || !separator_word(&words[at])
                || !next_is_number
                || !joins(&text[tokens[at - 1].end..token.start])
                || !joins(&text[token.end..tokens[at + 1].start])
            {
                finish(&mut run, plus);
            }
            at += 1;
            continue;
        };
        let end = tokens[at + used - 1].end;
        let mut gap = String::new();
        if let Some(last) = run.last() {
            let said = at > 0 && separator_word(&words[at - 1]) && tokens[at - 1].start >= last.end;
            gap = if said {
                " ".into()
            } else {
                text[last.end..token.start].to_string()
            };
            if !joins(&gap) {
                finish(&mut run, plus);
                gap = String::new();
            }
        }
        if run.is_empty() {
            plus = text[..token.start].ends_with('+');
        }
        run.push(Piece {
            start: token.start,
            end,
            digits,
            words: !written,
            gap,
        });
        at += used;
    }
    finish(&mut run, plus);
    runs.retain(|run| !part_of_a_name(text, run));
    runs
}

/// Whether a run is a part of an identifier, such as the last group of a UUID.
fn part_of_a_name(text: &str, run: &Run) -> bool {
    let (Some(first), Some(last)) = (run.pieces.first(), run.pieces.last()) else {
        return true;
    };
    let mut before = text[..first.start].chars().rev();
    let mut after = text[last.end..].chars();
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    (before.next() == Some('-') && letter(before.next()))
        || (after.next() == Some('-') && letter(after.next()))
}
