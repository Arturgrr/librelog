use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

const TOKENS: &str = "../../packages/design-system/src/tokens.css";
const LOCALES: &str = "../desktop/src/i18n/locales";
/// Messages only this app has.
const OWN_LOCALES: &str = "locales";
/// What changed in each version, by language.
const CHANGELOGS: &str = "../../packages/changelog/content/desktop";
const SOURCES: &str = "src";
/// The user docs, which the help answers from.
const DOCS: &str = "../../docs";
/// Its version is the one of every release.
const RELEASE: &str = "../desktop/package.json";
/// Set to 1, builds the app that takes the place of the current one: with its
/// id, its data and its updates.
const REPLACES: &str = "LIBRELOG_NATIVE_REPLACES";

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    println!("cargo:rerun-if-changed={TOKENS}");
    println!("cargo:rerun-if-changed={LOCALES}");
    println!("cargo:rerun-if-changed={OWN_LOCALES}");
    println!("cargo:rerun-if-changed={CHANGELOGS}");
    println!("cargo:rerun-if-changed={SOURCES}");
    let css = fs::read_to_string(TOKENS).expect("design system tokens");
    fs::write(out.join("tokens.rs"), palette(&css)).expect("generated palette");
    fs::write(out.join("catalogs.rs"), catalogs()).expect("generated catalogs");
    fs::write(out.join("changelogs.rs"), changelogs()).expect("generated changelogs");
    println!("cargo:rerun-if-changed={DOCS}");
    fs::write(out.join("docs.rs"), docs()).expect("generated docs");
    println!("cargo:rerun-if-changed={RELEASE}");
    println!("cargo:rustc-env=LIBRELOG_VERSION={}", version());
    println!("cargo:rerun-if-env-changed={REPLACES}");
    println!("cargo:rustc-check-cfg=cfg(replaces_current_app)");
    if env::var(REPLACES).is_ok_and(|value| value == "1") {
        println!("cargo:rustc-cfg=replaces_current_app");
    }
}

fn version() -> String {
    let package = fs::read_to_string(RELEASE).expect("package.json");
    let line = package
        .lines()
        .find_map(|line| line.trim().strip_prefix("\"version\": \""))
        .expect("version of the release");
    line.trim_end_matches(['"', ',']).to_owned()
}

/// The English notes are in the folder, and each translation in one of its own.
fn changelogs() -> String {
    let files = |folder: &Path| -> Vec<PathBuf> {
        let mut files: Vec<_> = fs::read_dir(folder)
            .expect("changelogs")
            .map(|entry| entry.expect("changelog").path())
            .collect();
        files.sort();
        files
    };
    let mut versions: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    let mut add = |locale: &str, file: PathBuf| {
        let version = file
            .file_stem()
            .and_then(|name| name.to_str())
            .expect("version")
            .to_owned();
        if file.extension().is_some_and(|end| end == "md") && version != "AGENTS" {
            let file = file.canonicalize().expect("changelog");
            versions
                .entry(version)
                .or_default()
                .push((locale.to_owned(), file));
        }
    };
    for path in files(Path::new(CHANGELOGS)) {
        if path.is_dir() {
            let locale = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("locale");
            files(&path).into_iter().for_each(|file| add(locale, file));
        } else {
            add("en", path);
        }
    }
    let mut output = String::from("static CHANGELOGS: &[(&str, &[(&str, &str)])] = &[\n");
    for (version, texts) in versions {
        writeln!(output, "({version:?}, &[").expect("string");
        for (locale, file) in texts {
            writeln!(output, "({locale:?}, include_str!({file:?})),").expect("string");
        }
        output.push_str("]),\n");
    }
    output.push_str("];\n");
    output
}

/// Each page with its path in the docs, such as `dictation`.
fn docs() -> String {
    let root = Path::new(DOCS).canonicalize().expect("docs");
    let mut pages = Vec::new();
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).expect("docs") {
            let path = entry.expect("docs").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|kind| kind == "mdx") {
                pages.push(path);
            }
        }
    }
    pages.sort();
    let mut output = String::from("const PAGES: &[(&str, &str)] = &[\n");
    for path in pages {
        let page = path.strip_prefix(&root).expect("inside").with_extension("");
        let page = page.to_string_lossy().replace('\\', "/");
        let path = path.to_string_lossy();
        writeln!(output, "({page:?}, include_str!({path:?})),").expect("string");
    }
    output.push_str("];\n");
    output
}

/// The colors of the design system, in light and dark. Shadows and sizes are not
/// colors and stay out.
fn palette(css: &str) -> String {
    let mut light = BTreeMap::new();
    let mut dark = BTreeMap::new();
    let mut rest = css;
    while let Some(open) = rest.find('{') {
        let selector = rest[..open]
            .rsplit(['}', '*', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_owned();
        rest = &rest[open + 1..];
        if selector.contains("@layer") {
            continue;
        }
        let close = rest.find('}').expect("closed token block");
        for declaration in rest[..close].split(';') {
            let Some((name, value)) = declaration
                .trim()
                .strip_prefix("--")
                .and_then(|declaration| declaration.split_once(':'))
            else {
                continue;
            };
            let entry = (name.replace('-', "_"), value.trim().to_owned());
            if selector.contains(":root") {
                light.insert(entry.0.clone(), entry.1.clone());
            }
            dark.insert(entry.0, entry.1);
        }
        rest = &rest[close + 1..];
    }
    let light = resolved(&light);
    let dark = resolved(&dark);
    assert_eq!(
        light.keys().collect::<Vec<_>>(),
        dark.keys().collect::<Vec<_>>()
    );
    let mut output = String::from("#[derive(Clone, Copy)]\npub struct Theme {\n");
    for name in light.keys() {
        writeln!(output, "pub {name}: gpui::Hsla,").expect("string");
    }
    output.push_str("}\nimpl Theme {\n");
    for (name, colors) in [("light", light), ("dark", dark)] {
        writeln!(output, "pub fn {name}() -> Self {{ Self {{").expect("string");
        for (token, color) in colors {
            writeln!(output, "{token}: gpui::rgba({color:#010x}).into(),").expect("string");
        }
        output.push_str("} }\n");
    }
    output.push_str("}\n");
    output
}

fn resolved(tokens: &BTreeMap<String, String>) -> BTreeMap<String, u32> {
    tokens
        .iter()
        .filter_map(|(name, value)| {
            let mut value = value.as_str();
            while let Some(target) = value
                .strip_prefix("var(--")
                .and_then(|value| value.strip_suffix(')'))
            {
                value = tokens
                    .get(&target.replace('-', "_"))
                    .unwrap_or_else(|| panic!("token {name} points to an unknown {target}"));
            }
            let hex = value.strip_prefix('#')?;
            let color = u32::from_str_radix(hex, 16).ok()?;
            match hex.len() {
                6 => Some((name.clone(), color << 8 | 0xff)),
                8 => Some((name.clone(), color)),
                _ => None,
            }
        })
        .collect()
}

/// Only the messages this app shows, from the catalogs of the current one. A
/// message that no catalog has fails the build instead of staying in English.
fn catalogs() -> String {
    let mut used = BTreeSet::new();
    messages_in(Path::new(SOURCES), &mut used);
    let mut output = String::from("pub static CATALOGS: &[(&str, &[(&str, &str)])] = &[\n");
    let mut locales: Vec<_> = fs::read_dir(LOCALES)
        .expect("catalogs")
        .map(|entry| entry.expect("catalog").path())
        .collect();
    locales.sort();
    for directory in locales {
        let locale = directory
            .file_name()
            .and_then(|name| name.to_str())
            .expect("locale");
        let Ok(contents) = fs::read_to_string(directory.join("messages.po")) else {
            continue;
        };
        let mut messages = parse_po(&contents);
        if let Ok(own) = fs::read_to_string(format!("{OWN_LOCALES}/{locale}/messages.po")) {
            messages.extend(parse_po(&own));
        }
        if locale == "en" {
            let missing: Vec<_> = used
                .iter()
                .filter(|key| !messages.contains_key(*key))
                .collect();
            assert!(
                missing.is_empty(),
                "messages without a translation: {missing:?}"
            );
        }
        writeln!(output, "({locale:?}, &[").expect("string");
        for key in &used {
            if let Some(text) = messages.get(key).filter(|text| !text.is_empty()) {
                writeln!(output, "({key:?}, {text:?}),").expect("string");
            }
        }
        output.push_str("]),\n");
    }
    output.push_str("];\n");
    output
}

fn messages_in(directory: &Path, used: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).expect("sources") {
        let path = entry.expect("source").path();
        if path.is_dir() {
            messages_in(&path, used);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let source = fs::read_to_string(&path).expect("source");
            for (at, _) in source.match_indices("tr(") {
                let starts_word = source[..at]
                    .chars()
                    .next_back()
                    .is_none_or(|before| !before.is_alphanumeric() && before != '_');
                if starts_word && let Some((text, _)) = literal(&source[at + 3..]) {
                    used.insert(text);
                }
            }
            for (at, call) in source.match_indices("tr_in(") {
                if let Some((context, rest)) = literal(&source[at + call.len()..])
                    && let Some((text, _)) = literal(rest.trim_start().trim_start_matches(','))
                {
                    used.insert(format!("{context}\u{4}{text}"));
                }
            }
        }
    }
}

fn literal(source: &str) -> Option<(String, &str)> {
    let source = source.trim_start().strip_prefix('"')?;
    let mut escaped = false;
    let end = source.find(|letter| {
        let ends = letter == '"' && !escaped;
        escaped = letter == '\\' && !escaped;
        ends
    })?;
    Some((unescape(&source[..end]), &source[end + 1..]))
}

fn unescape(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut letters = raw.chars();
    while let Some(letter) = letters.next() {
        match (letter, letter == '\\') {
            (_, true) => match letters.next() {
                Some('n') => text.push('\n'),
                Some('t') => text.push('\t'),
                Some(other) => text.push(other),
                None => {}
            },
            (letter, false) => text.push(letter),
        }
    }
    text
}

fn parse_po(contents: &str) -> BTreeMap<String, String> {
    let mut messages = BTreeMap::new();
    for entry in contents.split("\n\n") {
        let mut fields: BTreeMap<&str, String> = BTreeMap::new();
        let mut field = "";
        for line in entry.lines().filter(|line| !line.starts_with('#')) {
            let quoted = if line.starts_with('"') {
                line
            } else if let Some((name, quoted)) = line.split_once(' ') {
                field = name;
                quoted
            } else {
                continue;
            };
            if let Some((text, _)) = literal(quoted) {
                fields.entry(field).or_default().push_str(&text);
            }
        }
        if let (Some(id), Some(text)) = (fields.get("msgid"), fields.get("msgstr"))
            && !id.is_empty()
        {
            let key = match fields.get("msgctxt") {
                Some(context) => format!("{context}\u{4}{id}"),
                None => id.clone(),
            };
            messages.insert(key, text.clone());
        }
    }
    messages
}
