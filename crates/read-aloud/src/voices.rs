//! Which voice of macOS reads a language, from what `say -v '?'` lists.

/// Voices that are made to be funny.
const NOVELTIES: [&str; 19] = [
    "Albert",
    "Bad News",
    "Bahh",
    "Bells",
    "Boing",
    "Bubbles",
    "Cellos",
    "Fred",
    "Good News",
    "Jester",
    "Junior",
    "Kathy",
    "Organ",
    "Ralph",
    "Superstar",
    "Trinoids",
    "Whisper",
    "Wobble",
    "Zarvox",
];

#[cfg(target_os = "macos")]
pub async fn for_language(program: &std::path::Path, language: &str) -> Option<String> {
    let listed = tokio::process::Command::new(program)
        .args(["-v", "?"])
        .output()
        .await
        .ok()?;
    pick(&String::from_utf8_lossy(&listed.stdout), language).map(str::to_owned)
}

/// The name and the language of a line such as `Luciana   pt_BR   # Olá!`.
fn read(line: &str) -> Option<(&str, String)> {
    let (voice, _) = line.split_once('#')?;
    let (name, language) = voice.trim_end().rsplit_once(char::is_whitespace)?;
    Some((name.trim_end(), language.replace('_', "-").to_lowercase()))
}

/// How well it reads: the voices that were downloaded for it first, and none of
/// the small ones that every language has.
fn quality(name: &str) -> Option<u8> {
    match name.split_once(" (") {
        Some((_, kind)) if kind.starts_with("Premium") => Some(2),
        Some((_, kind)) if kind.starts_with("Enhanced") => Some(1),
        Some(_) => None,
        None => (!NOVELTIES.contains(&name)).then_some(0),
    }
}

/// The best voice of the language, of the same region when there is one.
fn pick<'a>(listed: &'a str, language: &str) -> Option<&'a str> {
    let wanted = language.replace('_', "-").to_lowercase();
    let base = |code: &str| code.split('-').next().unwrap_or_default().to_owned();
    let mut best = None;
    for (name, code) in listed.lines().filter_map(read) {
        if base(&code) != base(&wanted) {
            continue;
        }
        let Some(quality) = quality(name) else {
            continue;
        };
        let rank = (code == wanted, quality);
        if best.is_none_or(|(before, _)| rank > before) {
            best = Some((rank, name));
        }
    }
    best.map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_read_by_its_best_voice() {
        let listed = "Albert              en_US    # Hello! My name is Albert.\n\
             Eddy (English (US)) en_US    # Hello! My name is Eddy.\n\
             Daniel              en_GB    # Hello! My name is Daniel.\n\
             Samantha            en_US    # Hello! My name is Samantha.\n\
             Joana               pt_PT    # Olá! Chamo-me Joana.\n\
             Luciana             pt_BR    # Olá! Meu nome é Luciana.\n\
             Luciana (Enhanced)  pt_BR    # Olá! Meu nome é Luciana.\n";
        assert_eq!(pick(listed, "en-US"), Some("Samantha"));
        assert_eq!(pick(listed, "en"), Some("Daniel"));
        assert_eq!(pick(listed, "pt-BR"), Some("Luciana (Enhanced)"));
        assert_eq!(pick(listed, "pt_PT"), Some("Joana"));
        assert_eq!(pick(listed, "ja"), None);
    }
}
