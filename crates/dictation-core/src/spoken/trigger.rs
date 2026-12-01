//! Symbols named after a trigger word: "symbol comma" is ",", "símbolo arroba" is "@", and the
//! person's own names ("symbol smiley") type what they chose. The trigger keeps names that are
//! also ordinary words ("ponto", "dois pontos", "dash") from being taken when they are meant as
//! words. Matching ignores case and accents, needs word boundaries and takes the longest name
//! ("ponto e vírgula" over "ponto"); a trigger followed by no known name stays as said. The
//! commas, periods and spaces a model puts around the command go with it, and each symbol
//! joins its neighbours as written text joins them.

use super::{Language, SymbolTrigger, fold, phrase_at, skip, trim_end, word_start};

/// Which neighbours a symbol takes a space from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Join {
    /// Closes what came before: no space before it, one after ("word, next").
    Previous,
    /// Opens what comes after: a space before it, none after ("word (next").
    Next,
    /// Joins the words on both sides ("my_variable", "a/b").
    Both,
    /// Stands between spaces as a word does ("a + b").
    Spaced,
}

type Name = (&'static str, &'static str, Join);

const DEFAULT_TRIGGERS: &[&str] = &["symbol", "simbolo"];

const ENGLISH: &[Name] = &[
    ("comma", ",", Join::Previous),
    ("period", ".", Join::Previous),
    ("full stop", ".", Join::Previous),
    ("dot", ".", Join::Both),
    ("colon", ":", Join::Previous),
    ("semicolon", ";", Join::Previous),
    ("question mark", "?", Join::Previous),
    ("exclamation mark", "!", Join::Previous),
    ("exclamation point", "!", Join::Previous),
    ("ellipsis", "…", Join::Previous),
    ("hyphen", "-", Join::Both),
    ("dash", "-", Join::Both),
    ("en dash", "–", Join::Spaced),
    ("em dash", "—", Join::Both),
    ("underscore", "_", Join::Both),
    ("slash", "/", Join::Both),
    ("forward slash", "/", Join::Both),
    ("backslash", "\\", Join::Both),
    ("pipe", "|", Join::Spaced),
    ("ampersand", "&", Join::Spaced),
    ("asterisk", "*", Join::Both),
    ("star", "*", Join::Both),
    ("plus", "+", Join::Spaced),
    ("minus", "-", Join::Spaced),
    ("equals", "=", Join::Spaced),
    ("equal sign", "=", Join::Spaced),
    ("less than", "<", Join::Spaced),
    ("greater than", ">", Join::Spaced),
    ("percent", "%", Join::Previous),
    ("dollar", "$", Join::Next),
    ("dollar sign", "$", Join::Next),
    ("euro", "€", Join::Next),
    ("pound sign", "£", Join::Next),
    ("at", "@", Join::Both),
    ("at sign", "@", Join::Both),
    ("hash", "#", Join::Next),
    ("hashtag", "#", Join::Next),
    ("caret", "^", Join::Both),
    ("tilde", "~", Join::Both),
    ("backtick", "`", Join::Both),
    ("apostrophe", "'", Join::Both),
    ("quote", "\"", Join::Both),
    ("single quote", "'", Join::Both),
    ("open paren", "(", Join::Next),
    ("open parenthesis", "(", Join::Next),
    ("close paren", ")", Join::Previous),
    ("close parenthesis", ")", Join::Previous),
    ("open bracket", "[", Join::Next),
    ("close bracket", "]", Join::Previous),
    ("open brace", "{", Join::Next),
    ("close brace", "}", Join::Previous),
    ("degree", "°", Join::Previous),
    ("degrees", "°", Join::Previous),
    ("copyright", "©", Join::Spaced),
    ("registered", "®", Join::Previous),
    ("trademark", "™", Join::Previous),
    ("bullet", "•", Join::Spaced),
    ("arrow", "→", Join::Spaced),
    ("right arrow", "→", Join::Spaced),
    ("left arrow", "←", Join::Spaced),
    ("section", "§", Join::Next),
];

const PORTUGUESE: &[Name] = &[
    ("virgula", ",", Join::Previous),
    ("ponto", ".", Join::Previous),
    ("ponto final", ".", Join::Previous),
    ("dois pontos", ":", Join::Previous),
    ("ponto e virgula", ";", Join::Previous),
    ("interrogacao", "?", Join::Previous),
    ("ponto de interrogacao", "?", Join::Previous),
    ("exclamacao", "!", Join::Previous),
    ("ponto de exclamacao", "!", Join::Previous),
    ("reticencias", "…", Join::Previous),
    ("hifen", "-", Join::Both),
    ("traco", "-", Join::Both),
    ("travessao", "—", Join::Both),
    ("underline", "_", Join::Both),
    ("sublinhado", "_", Join::Both),
    ("barra", "/", Join::Both),
    ("barra invertida", "\\", Join::Both),
    ("barra vertical", "|", Join::Spaced),
    ("e comercial", "&", Join::Spaced),
    ("asterisco", "*", Join::Both),
    ("mais", "+", Join::Spaced),
    ("menos", "-", Join::Spaced),
    ("igual", "=", Join::Spaced),
    ("menor que", "<", Join::Spaced),
    ("maior que", ">", Join::Spaced),
    ("porcentagem", "%", Join::Previous),
    ("por cento", "%", Join::Previous),
    ("cifrao", "$", Join::Next),
    ("euro", "€", Join::Next),
    ("arroba", "@", Join::Both),
    ("cerquilha", "#", Join::Next),
    ("hashtag", "#", Join::Next),
    ("til", "~", Join::Both),
    ("circunflexo", "^", Join::Both),
    ("crase", "`", Join::Both),
    ("apostrofo", "'", Join::Both),
    ("aspas", "\"", Join::Both),
    ("abre parenteses", "(", Join::Next),
    ("fecha parenteses", ")", Join::Previous),
    ("abre colchetes", "[", Join::Next),
    ("fecha colchetes", "]", Join::Previous),
    ("abre chaves", "{", Join::Next),
    ("fecha chaves", "}", Join::Previous),
    ("grau", "°", Join::Previous),
    ("graus", "°", Join::Previous),
    ("copyright", "©", Join::Spaced),
    ("marca registrada", "®", Join::Previous),
    ("marcador", "•", Join::Spaced),
    ("seta", "→", Join::Spaced),
    ("paragrafo", "§", Join::Next),
];

/// The most of the person's own names that are read.
const MAX_CUSTOM: usize = 200;

/// `text` folded into its words, as the tables are written.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '!' | '?'))
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().map(fold).collect())
        .collect()
}

struct Symbol {
    words: Vec<String>,
    write: String,
    join: Join,
}

/// `transcript` with each symbol named after the trigger word typed in its place.
pub(super) fn apply(transcript: &str, languages: &[Language], trigger: &SymbolTrigger) -> String {
    let triggers: Vec<Vec<String>> = match trigger.word.as_deref().map(words) {
        Some(word) if !word.is_empty() => vec![word],
        _ => DEFAULT_TRIGGERS.iter().map(|word| words(word)).collect(),
    };
    let tables: &[&[Name]] = match languages {
        [] => &[ENGLISH, PORTUGUESE],
        _ if languages.contains(&Language::English)
            && languages.contains(&Language::Portuguese) =>
        {
            &[ENGLISH, PORTUGUESE]
        }
        _ if languages.contains(&Language::Portuguese) => &[PORTUGUESE],
        _ => &[ENGLISH],
    };
    let mut symbols: Vec<Symbol> = trigger
        .symbols
        .iter()
        .take(MAX_CUSTOM)
        .filter(|symbol| !symbol.write.is_empty())
        .map(|symbol| Symbol {
            words: words(&symbol.say),
            write: symbol.write.clone(),
            join: Join::Spaced,
        })
        .filter(|symbol| !symbol.words.is_empty())
        .collect();
    symbols.extend(
        tables
            .iter()
            .flat_map(|table| table.iter())
            .map(|(say, write, join)| Symbol {
                words: words(say),
                write: (*write).to_owned(),
                join: *join,
            }),
    );
    // The longest name wins; among names as long, the person's own come first.
    symbols.sort_by_key(|symbol| std::cmp::Reverse(symbol.words.len()));

    let chars: Vec<char> = transcript.chars().collect();
    let mut out = String::with_capacity(transcript.len());
    // Where the last symbol written ends, so trimming never removes it.
    let mut floor = 0;
    let mut index = 0;
    while index < chars.len() {
        if word_start(&chars, index)
            && let Some(after_trigger) = triggers.iter().find_map(|trigger| {
                let words: Vec<&str> = trigger.iter().map(String::as_str).collect();
                phrase_at(&chars, index, &words)
            })
        {
            let name = skip(&chars, after_trigger, &[',']);
            let found = (name > after_trigger)
                .then(|| {
                    symbols.iter().find_map(|symbol| {
                        let words: Vec<&str> = symbol.words.iter().map(String::as_str).collect();
                        phrase_at(&chars, name, &words).map(|end| (symbol, end))
                    })
                })
                .flatten();
            if let Some((symbol, end)) = found {
                let next = skip(&chars, end, &[',', '.']);
                write(&mut out, symbol, floor, chars.get(next).copied());
                floor = out.len();
                index = next;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn write(out: &mut String, symbol: &Symbol, floor: usize, next: Option<char>) {
    match symbol.join {
        Join::Previous | Join::Both => trim_end(out, &[','], floor),
        Join::Next | Join::Spaced => {
            trim_end(out, &[','], floor);
            if out
                .chars()
                .next_back()
                .is_some_and(|last| !matches!(last, '\n' | '(' | '[' | '{' | '"'))
            {
                out.push(' ');
            }
        }
    }
    out.push_str(&symbol.write);
    let spaced_after = match symbol.join {
        Join::Previous | Join::Spaced => next.is_some_and(|c| c.is_alphanumeric() || c == '('),
        Join::Next | Join::Both => false,
    };
    if spaced_after {
        out.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spoken::SpokenSymbol;

    fn english(text: &str) -> String {
        apply(text, &[Language::English], &SymbolTrigger::default())
    }

    fn portuguese(text: &str) -> String {
        apply(text, &[Language::Portuguese], &SymbolTrigger::default())
    }

    #[test]
    fn symbols_named_after_the_trigger_join_their_words_as_written_text_does() {
        assert_eq!(english("hello symbol comma world"), "hello, world");
        assert_eq!(english("Hello, symbol comma, world."), "Hello, world.");
        assert_eq!(
            english("call foo symbol open paren symbol close paren"),
            "call foo ()"
        );
        assert_eq!(english("my symbol underscore variable"), "my_variable");
        assert_eq!(english("a symbol plus b symbol equals c"), "a + b = c");
        assert_eq!(english("Is it done Symbol question mark"), "Is it done?");
        assert_eq!(english("costs symbol dollar 5"), "costs $5");
        assert_eq!(
            english("node symbol dash symbol dash version"),
            "node--version"
        );
        assert_eq!(
            portuguese("Lista símbolo dois pontos pão símbolo ponto e vírgula leite"),
            "Lista: pão; leite"
        );
        assert_eq!(portuguese("isso símbolo barra invertida n"), "isso\\n");
    }

    #[test]
    fn names_are_ordinary_words_without_the_trigger_and_an_unknown_name_stays() {
        for text in [
            "dois pontos no jogo",
            "a dash of salt",
            "the symbol of peace",
            "symbol",
            "",
        ] {
            assert_eq!(english(text), text);
            assert_eq!(portuguese(text), text);
        }
    }

    #[test]
    fn the_persons_own_trigger_and_names_win() {
        let trigger = SymbolTrigger {
            word: Some("Literal".into()),
            symbols: vec![
                SpokenSymbol {
                    say: "smiley".into(),
                    write: ":)".into(),
                },
                SpokenSymbol {
                    say: "comma".into(),
                    write: "COMMA".into(),
                },
            ],
        };
        assert_eq!(
            apply("thanks literal smiley see you", &[], &trigger),
            "thanks :) see you"
        );
        assert_eq!(
            apply("a literal comma b", &[Language::English], &trigger),
            "a COMMA b"
        );
        assert_eq!(
            apply("a symbol comma b", &[Language::English], &trigger),
            "a symbol comma b"
        );
    }
}
