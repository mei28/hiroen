//! Widths, cutting and ages of text.

use ratatui::buffer::CellWidth;
use unicode_segmentation::UnicodeSegmentation;

use crate::model::Timestamp;

/// Text as it may reach the terminal. A tab becomes four spaces. Anything the terminal would
/// obey instead of showing, or that would reorder the line around it, becomes a visible sign.
pub fn clean(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\t' => clean.push_str("    "),
            '\0'..='\u{1f}' => clean.extend(char::from_u32(0x2400 + u32::from(character))),
            '\u{7f}' => clean.push('␡'),
            '\u{80}'..='\u{9f}'
            | '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => clean.push(char::REPLACEMENT_CHARACTER),
            _ => clean.push(character),
        }
    }
    clean
}

/// A message of several lines, for a place that has room for one.
pub fn one_line(text: &str) -> String {
    text.lines().collect::<Vec<_>>().join(" ")
}

/// The number of terminal cells `text` takes.
pub fn width(text: &str) -> usize {
    prefix(text, usize::MAX).1
}

/// The longest start of `text` that fits into `room` cells, and the cells it takes.
pub fn prefix(text: &str, room: usize) -> (&str, usize) {
    let mut used = 0;
    for (start, grapheme) in text.grapheme_indices(true) {
        let width = usize::from(grapheme.cell_width());
        if used + width > room {
            return (&text[..start], used);
        }
        used += width;
    }
    (text, used)
}

/// The longest end of `text` that fits into `room` cells.
pub fn suffix(text: &str, room: usize) -> &str {
    let mut used = 0;
    let mut start = text.len();
    for (before, grapheme) in text.grapheme_indices(true).rev() {
        used += usize::from(grapheme.cell_width());
        if used > room {
            break;
        }
        start = before;
    }
    &text[start..]
}

/// `text` without its last grapheme, which can be several characters.
pub fn without_last(text: &str) -> &str {
    let last = text.grapheme_indices(true).next_back();
    last.map_or(text, |(start, _)| &text[..start])
}

/// The age as git's `%cr` words it, without " ago".
pub fn long_age(time: Timestamp, now: Timestamp) -> String {
    let count = |number: i64, unit: &str| {
        let plural = if number == 1 { "" } else { "s" };
        format!("{number} {unit}{plural}")
    };
    match Age::between(time, now) {
        Age::Future => "in the future".into(),
        Age::Seconds(number) => count(number, "second"),
        Age::Minutes(number) => count(number, "minute"),
        Age::Hours(number) => count(number, "hour"),
        Age::Days(number) => count(number, "day"),
        Age::Weeks(number) => count(number, "week"),
        Age::Months(number) => count(number, "month"),
        Age::Years(years, 0) => count(years, "year"),
        Age::Years(years, months) => {
            format!("{}, {}", count(years, "year"), count(months, "month"))
        }
    }
}

/// The age in at most four cells, up to 999 years.
pub fn short_age(time: Timestamp, now: Timestamp) -> String {
    match Age::between(time, now) {
        Age::Future => "soon".into(),
        Age::Seconds(number) => format!("{number}s"),
        Age::Minutes(number) => format!("{number}m"),
        Age::Hours(number) => format!("{number}h"),
        Age::Days(number) => format!("{number}d"),
        Age::Weeks(number) => format!("{number}w"),
        Age::Months(number) => format!("{number}mo"),
        Age::Years(years, _) => format!("{years}y"),
    }
}

enum Age {
    Future,
    Seconds(i64),
    Minutes(i64),
    Hours(i64),
    Days(i64),
    Weeks(i64),
    Months(i64),
    /// Years and the months on top of them.
    Years(i64, i64),
}

impl Age {
    /// The limits and the rounding of `show_date_relative` in git's date.c.
    fn between(time: Timestamp, now: Timestamp) -> Self {
        let seconds = now.saturating_sub(time);
        if seconds < 0 {
            return Self::Future;
        }
        if seconds < 90 {
            return Self::Seconds(seconds);
        }
        let minutes = (seconds + 30) / 60;
        if minutes < 90 {
            return Self::Minutes(minutes);
        }
        let hours = (minutes + 30) / 60;
        if hours < 36 {
            return Self::Hours(hours);
        }
        let days = (hours + 12) / 24;
        if days < 14 {
            return Self::Days(days);
        }
        if days < 70 {
            return Self::Weeks((days + 3) / 7);
        }
        if days < 365 {
            return Self::Months((days + 15) / 30);
        }
        if days < 1825 {
            let months = (days * 12 * 2 + 365) / (365 * 2);
            return Self::Years(months / 12, months % 12);
        }
        Self::Years((days + 183) / 365, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_become_visible() {
        assert_eq!(
            clean("a\u{1b}[31mred\u{7}\r\n\u{7f}"),
            "a␛[31mred␇␍␊␡",
            "an escape sequence must not reach the terminal"
        );
        assert_eq!(
            clean("\u{9b}31m"),
            "\u{fffd}31m",
            "C1 controls also start sequences"
        );
    }

    #[test]
    fn characters_that_reorder_a_line_become_visible() {
        assert_eq!(
            clean("a\u{202e}b\u{2066}c\u{200f}d\u{2028}e"),
            "a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}e"
        );
    }

    #[test]
    fn a_tab_is_four_spaces() {
        assert_eq!(clean("\tif x:\t# y"), "    if x:    # y");
    }

    #[test]
    fn japanese_and_joined_emoji_stay_as_they_are() {
        assert_eq!(clean("日本語 👨‍👩‍👧 é"), "日本語 👨‍👩‍👧 é");
    }

    #[test]
    fn width_counts_terminal_cells() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("日本語.md"), 9);
        assert_eq!(width("👨‍👩‍👧"), 2);
        assert_eq!(width("か\u{3099}"), 2);
        assert_eq!(width("● − ↑"), 5);
        assert_eq!(
            width("ｶﾞ"),
            2,
            "a halfwidth voiced mark takes a cell of its own"
        );
    }

    #[test]
    fn a_prefix_never_splits_a_wide_character_or_a_grapheme() {
        assert_eq!(prefix("日本語", 6), ("日本語", 6));
        assert_eq!(prefix("日本語", 5), ("日本", 4));
        assert_eq!(prefix("👨‍👩‍👧x", 1), ("", 0));
        assert_eq!(prefix("e\u{301}x", 1), ("e\u{301}", 1));
        assert_eq!(prefix("abc", 0), ("", 0));
    }

    #[test]
    fn a_suffix_never_splits_a_wide_character_or_a_grapheme() {
        assert_eq!(suffix("日本語", 6), "日本語");
        assert_eq!(suffix("日本語", 5), "本語");
        assert_eq!(suffix("x👨‍👩‍👧", 1), "");
        assert_eq!(suffix("xe\u{301}", 1), "e\u{301}");
        assert_eq!(suffix("abc", 0), "");
    }

    /// What git 2.56.1 printed for `%cr` with GIT_TEST_DATE_NOW, without its " ago".
    #[test]
    fn the_long_age_is_the_one_git_prints() {
        for (seconds, expected) in [
            (-5, "in the future"),
            (0, "0 seconds"),
            (1, "1 second"),
            (89, "89 seconds"),
            (90, "2 minutes"),
            (5369, "89 minutes"),
            (5370, "2 hours"),
            (127_799, "2 days"),
            (1_166_399, "2 weeks"),
            (6_004_799, "2 months"),
            (31_536_000, "1 year"),
            (33_000_000, "1 year, 1 month"),
            (60_000_000, "1 year, 11 months"),
            (157_636_799, "5 years"),
            (200_000_000, "6 years"),
        ] {
            assert_eq!(long_age(1_800_000_000 - seconds, 1_800_000_000), expected);
        }
    }

    #[test]
    fn the_short_age_keeps_the_largest_unit() {
        for (seconds, expected) in [
            (-5, "soon"),
            (30, "30s"),
            (65 * 60, "65m"),
            (20 * 3600, "20h"),
            (4 * 86_400, "4d"),
            (15 * 86_400, "2w"),
            (270 * 86_400, "9mo"),
            (420 * 86_400, "1y"),
            (800 * 86_400, "2y"),
        ] {
            assert_eq!(short_age(1_800_000_000 - seconds, 1_800_000_000), expected);
        }
    }
}
