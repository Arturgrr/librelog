/// A path as Terminal's drag and drop types it: spaces and the shell's special characters behind
/// a backslash, which terminal agents such as Claude Code read as one path to attach. A Windows
/// path is quoted instead, as Windows Terminal does.
pub fn shell_escape_path(path: &str) -> String {
    if is_windows(path) {
        let plain = |c: char| c.is_ascii_alphanumeric() || "_:.\\-".contains(c);
        return if path.chars().all(plain) {
            path.to_owned()
        } else {
            format!("\"{path}\"")
        };
    }
    let mut escaped = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_whitespace() || "!\"#$&'()*,;<=>?[\\]^`{|}~".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn is_windows(path: &str) -> bool {
    match path.as_bytes() {
        [b'\\', b'\\', ..] => true,
        [drive, b':', b'\\', ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::shell_escape_path;

    #[test]
    fn a_path_is_escaped_as_terminals_drag_and_drop_does_and_a_windows_one_quoted() {
        for (path, escaped) in [
            (
                "/Users/a/Library/Application Support/Librelog (1)/it's.png",
                r"/Users/a/Library/Application\ Support/Librelog\ \(1\)/it\'s.png",
            ),
            ("/a/b-c_d.e@f+g:h/é.png", "/a/b-c_d.e@f+g:h/é.png"),
            (
                r"C:\Users\Ana Lima\sheet.png",
                r#""C:\Users\Ana Lima\sheet.png""#,
            ),
            (r"C:\Users\ana\sheet.png", r"C:\Users\ana\sheet.png"),
        ] {
            assert_eq!(shell_escape_path(path), escaped);
        }
    }
}
