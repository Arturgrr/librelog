const MAX_MENU_BAR_LABEL_WIDTH: usize = 30;

use std::time::Duration;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub fn menu_bar_title(
    is_recording: bool,
    recording_title: Option<&str>,
    elapsed: Option<Duration>,
) -> Option<String> {
    if !is_recording {
        return None;
    }

    let title = recording_title
        .map(|title| title.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|title| !title.is_empty())
        .map(|title| compact_title(&title, MAX_MENU_BAR_LABEL_WIDTH));

    match (elapsed.map(format_elapsed), title) {
        (Some(elapsed), Some(title)) => Some(format!("{elapsed} · {title}")),
        (Some(elapsed), None) => Some(elapsed),
        (None, title) => title,
    }
}

/// `4:05` under an hour, `1:02:03` after.
pub fn format_elapsed(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn compact_title(title: &str, max_width: usize) -> String {
    if title.width() <= max_width {
        return title.to_string();
    }

    let mut compact = String::new();
    let mut width = 0;
    for character in title.chars() {
        let character_width = character.width().unwrap_or(0);
        if width + character_width >= max_width {
            break;
        }
        compact.push(character);
        width += character_width;
    }

    format!("{compact}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_recording_title_only_while_recording() {
        assert_eq!(
            menu_bar_title(true, Some("  Customer   call "), None),
            Some("Customer call".to_string())
        );
        assert_eq!(menu_bar_title(false, Some("Customer call"), None), None);
        assert_eq!(menu_bar_title(true, None, None), None);
        assert_eq!(menu_bar_title(true, Some("  "), None), None);

        assert_eq!(
            menu_bar_title(
                true,
                Some("Sprint retrospective and planning session"),
                None
            ),
            Some("Sprint retrospective and plan…".to_string())
        );
    }

    #[test]
    fn shows_the_elapsed_recording_time_before_the_title() {
        assert_eq!(
            menu_bar_title(true, Some("Customer call"), Some(Duration::from_secs(245))),
            Some("4:05 · Customer call".to_string())
        );
        assert_eq!(
            menu_bar_title(true, None, Some(Duration::from_secs(3723))),
            Some("1:02:03".to_string())
        );
        assert_eq!(
            menu_bar_title(false, None, Some(Duration::from_secs(5))),
            None
        );
    }
}
