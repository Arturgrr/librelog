//! Emoji said by name: "thumbs up emoji" and "emoji de joinha" are typed as 👍. The word
//! "emoji" is required, so "thumbs up" alone stays as words. Commas and periods a model puts
//! right after the phrase go with it.

use super::{Language, phrase_at, skip, trim_end, word_start};

type Emoji = (&'static [&'static str], &'static str);

const NAMES: &[Emoji] = &[
    (&["thumbs", "up"], "👍"),
    (&["thumbs", "down"], "👎"),
    (&["smiley"], "😃"),
    (&["smile"], "😄"),
    (&["smiling", "face"], "😊"),
    (&["laughing"], "😂"),
    (&["crying", "laughing"], "😂"),
    (&["crying"], "😢"),
    (&["sad"], "😞"),
    (&["wink"], "😉"),
    (&["winking"], "😉"),
    (&["heart"], "❤️"),
    (&["red", "heart"], "❤️"),
    (&["fire"], "🔥"),
    (&["party"], "🎉"),
    (&["party", "popper"], "🎉"),
    (&["tada"], "🎉"),
    (&["rocket"], "🚀"),
    (&["check", "mark"], "✅"),
    (&["checkmark"], "✅"),
    (&["cross", "mark"], "❌"),
    (&["eyes"], "👀"),
    (&["thinking"], "🤔"),
    (&["thinking", "face"], "🤔"),
    (&["clap"], "👏"),
    (&["clapping"], "👏"),
    (&["pray"], "🙏"),
    (&["praying", "hands"], "🙏"),
    (&["ok", "hand"], "👌"),
    (&["wave"], "👋"),
    (&["waving", "hand"], "👋"),
    (&["star"], "⭐"),
    (&["hundred"], "💯"),
    (&["one", "hundred"], "💯"),
    (&["muscle"], "💪"),
    (&["sunglasses"], "😎"),
    (&["cool"], "😎"),
    (&["skull"], "💀"),
    (&["shrug"], "🤷"),
    (&["face", "palm"], "🤦"),
    (&["facepalm"], "🤦"),
    (&["warning"], "⚠️"),
    (&["coffee"], "☕"),
    (&["sparkles"], "✨"),
    (&["grimacing"], "😬"),
];

const NOMES: &[Emoji] = &[
    (&["joinha"], "👍"),
    (&["positivo"], "👍"),
    (&["negativo"], "👎"),
    (&["sorriso"], "😄"),
    (&["sorrindo"], "😊"),
    (&["risada"], "😂"),
    (&["rindo"], "😂"),
    (&["chorando"], "😢"),
    (&["triste"], "😞"),
    (&["piscadinha"], "😉"),
    (&["piscando"], "😉"),
    (&["coracao"], "❤️"),
    (&["fogo"], "🔥"),
    (&["festa"], "🎉"),
    (&["foguete"], "🚀"),
    (&["check"], "✅"),
    (&["certo"], "✅"),
    (&["errado"], "❌"),
    (&["olhos"], "👀"),
    (&["olhinhos"], "👀"),
    (&["pensando"], "🤔"),
    (&["palmas"], "👏"),
    (&["aplausos"], "👏"),
    (&["maos", "juntas"], "🙏"),
    (&["rezando"], "🙏"),
    (&["oracao"], "🙏"),
    (&["ok"], "👌"),
    (&["tchau"], "👋"),
    (&["acenando"], "👋"),
    (&["estrela"], "⭐"),
    (&["cem"], "💯"),
    (&["musculo"], "💪"),
    (&["forca"], "💪"),
    (&["oculos", "escuros"], "😎"),
    (&["caveira"], "💀"),
    (&["alerta"], "⚠️"),
    (&["cafe"], "☕"),
    (&["brilho"], "✨"),
    (&["brilhos"], "✨"),
];

/// `transcript` with emoji named in `languages` typed as the emoji.
pub(super) fn apply(transcript: &str, languages: &[Language]) -> String {
    let chars: Vec<char> = transcript.chars().collect();
    let mut out = String::with_capacity(transcript.len());
    let mut index = 0;
    while index < chars.len() {
        if word_start(&chars, index)
            && let Some((end, emoji)) = match_at(&chars, index, languages)
        {
            trim_end(&mut out, &[], 0);
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(emoji);
            index = skip(&chars, end, &[',', '.']);
            if index < chars.len() && chars[index] != '\n' {
                out.push(' ');
            }
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn match_at(chars: &[char], start: usize, languages: &[Language]) -> Option<(usize, &'static str)> {
    for language in languages {
        match language {
            // "<name> emoji"
            Language::English => {
                for (words, emoji) in NAMES {
                    if let Some(end) = phrase_at(chars, start, words)
                        && let Some(end) = phrase_at(chars, skip(chars, end, &[]), &["emoji"])
                    {
                        return Some((end, emoji));
                    }
                }
            }
            // "emoji de <nome>" or "emoji <nome>"
            Language::Portuguese => {
                let Some(after) = phrase_at(chars, start, &["emoji"]) else {
                    continue;
                };
                let mut name_start = skip(chars, after, &[]);
                if let Some(end) = phrase_at(chars, name_start, &["de"]) {
                    name_start = skip(chars, end, &[]);
                }
                for (words, emoji) in NOMES {
                    if let Some(end) = phrase_at(chars, name_start, words) {
                        return Some((end, emoji));
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_named_emoji() {
        assert_eq!(
            apply("Great job thumbs up emoji.", &[Language::English]),
            "Great job 👍"
        );
        assert_eq!(
            apply("Parabéns emoji de foguete", &[Language::Portuguese]),
            "Parabéns 🚀"
        );
        assert_eq!(
            apply("thumbs up to the team", &[Language::English]),
            "thumbs up to the team"
        );
        assert_eq!(
            apply("Fire emoji, then more", &[Language::English]),
            "🔥 then more"
        );
    }
}
