//! Taking the last dictation back out of the field it went into: only while the text right
//! before the caret is still exactly what was typed and nothing is selected, so an undo never
//! erases words the person wrote since.

/// The longest dictation an undo erases: past this, the field is not read far enough back to
/// be sure, and Backspace takes long.
pub const MAX_UNDO_CHARS: usize = 2_000;

/// How many Backspaces take `inserted` back out of a field whose caret has `before` behind it and
/// `selected` selected, or `None` when it can't be done safely.
pub fn undo_backspaces(before: &str, selected: &str, inserted: &str) -> Option<usize> {
    if inserted.is_empty() || !selected.is_empty() || !before.ends_with(inserted) {
        return None;
    }
    let count = inserted.chars().count();
    // Apps disagree on how many Backspaces a joined emoji, an accent typed apart from its
    // letter or a Windows line break takes, so text with them is left alone.
    let uncertain = inserted.contains("\r\n")
        || inserted.chars().any(|c| {
            matches!(c,
                '\u{0300}'..='\u{036F}'
                    | '\u{200D}'
                    | '\u{FE00}'..='\u{FE0F}'
                    | '\u{1F1E6}'..='\u{1F1FF}'
                    | '\u{1F3FB}'..='\u{1F3FF}'
                    | '\u{E0020}'..='\u{E007F}')
        });
    (count <= MAX_UNDO_CHARS && !uncertain).then_some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erases_only_text_still_right_before_the_caret() {
        assert_eq!(
            undo_backspaces("Hi there. Hello world", "", " Hello world"),
            Some(12)
        );
        assert_eq!(undo_backspaces("Hello world!", "", "Hello world"), None);
        assert_eq!(undo_backspaces("Hello world", "world", "Hello world"), None);
        assert_eq!(undo_backspaces("Hello", "", ""), None);
    }

    #[test]
    fn leaves_text_whose_backspaces_vary_by_app() {
        assert_eq!(undo_backspaces("ok 👍🏽", "", "ok 👍🏽"), None);
        assert_eq!(undo_backspaces("a\r\nb", "", "a\r\nb"), None);
        assert_eq!(undo_backspaces("olá 👍", "", "olá 👍"), Some(5));
    }
}
