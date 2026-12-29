//! Color roles. The only place that names colors.

use std::collections::HashMap;

use ratatui::style::{Color, Modifier, Style};
use thiserror::Error;

use crate::model::Syntax;

/// What a piece of text is. [`Theme::text`] decides how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Plain,
    Strong,
    Dim,
    Heading,
    Hunk,
    /// The rules around the page and the brackets around a ref.
    Frame,
    /// The bar beside the selected row.
    Bar,
    LineNumber,
    Added,
    Removed,
    Modified,
    Renamed,
    Staged,
    MergeCommit,
    /// The branch or worktree hiroen looks at.
    Current,
    LocalRef,
    RemoteRef,
    TagRef,
    Error,
    Syntax(Syntax),
}

/// The background of a diff line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tint {
    Added,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Background {
    Selection,
    /// Of a whole line of a diff.
    Line(Tint),
    /// Of the words in it that changed.
    Words(Tint),
}

/// What has a color of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Text(Role),
    Background(Background),
}

impl Part {
    /// The names of the parts in the configuration.
    pub fn names() -> impl Iterator<Item = &'static str> {
        PARTS.iter().map(|(name, ..)| *name)
    }

    /// The part with this name in the configuration.
    pub fn named(name: &str) -> Option<Self> {
        let (_, part, _) = PARTS.iter().find(|(known, ..)| *known == name)?;
        Some(*part)
    }
}

/// The parts by their names, each with its standard color of the terminal's palette. A background
/// has none: it is mixed from what the terminal reports.
const PARTS: [(&str, Part, Option<u8>); 28] = [
    ("dim", Part::Text(Role::Dim), Some(8)),
    ("heading", Part::Text(Role::Heading), Some(3)),
    ("hunk", Part::Text(Role::Hunk), Some(6)),
    ("frame", Part::Text(Role::Frame), Some(8)),
    ("selection_bar", Part::Text(Role::Bar), Some(1)),
    ("line_number", Part::Text(Role::LineNumber), Some(8)),
    ("added", Part::Text(Role::Added), Some(2)),
    ("removed", Part::Text(Role::Removed), Some(1)),
    ("modified", Part::Text(Role::Modified), Some(4)),
    ("renamed", Part::Text(Role::Renamed), Some(5)),
    ("staged", Part::Text(Role::Staged), Some(6)),
    ("merge_commit", Part::Text(Role::MergeCommit), Some(5)),
    ("current", Part::Text(Role::Current), Some(2)),
    ("local_branch", Part::Text(Role::LocalRef), Some(2)),
    ("remote_branch", Part::Text(Role::RemoteRef), Some(4)),
    ("tag", Part::Text(Role::TagRef), Some(3)),
    ("error", Part::Text(Role::Error), Some(1)),
    (
        "syntax_comment",
        Part::Text(Role::Syntax(Syntax::Comment)),
        Some(8),
    ),
    (
        "syntax_string",
        Part::Text(Role::Syntax(Syntax::String)),
        Some(2),
    ),
    (
        "syntax_type",
        Part::Text(Role::Syntax(Syntax::Type)),
        Some(3),
    ),
    (
        "syntax_function",
        Part::Text(Role::Syntax(Syntax::Function)),
        Some(4),
    ),
    (
        "syntax_keyword",
        Part::Text(Role::Syntax(Syntax::Keyword)),
        Some(5),
    ),
    (
        "syntax_constant",
        Part::Text(Role::Syntax(Syntax::Constant)),
        Some(6),
    ),
    (
        "selection_background",
        Part::Background(Background::Selection),
        None,
    ),
    (
        "added_background",
        Part::Background(Background::Line(Tint::Added)),
        None,
    ),
    (
        "removed_background",
        Part::Background(Background::Line(Tint::Removed)),
        None,
    ),
    (
        "added_words_background",
        Part::Background(Background::Words(Tint::Added)),
        None,
    ),
    (
        "removed_words_background",
        Part::Background(Background::Words(Tint::Removed)),
        None,
    ),
];

fn standard() -> HashMap<Part, Color> {
    let parts = PARTS.iter();
    parts
        .filter_map(|(_, part, index)| Some((*part, Color::Indexed((*index)?))))
        .collect()
}

pub type Rgb = (u8, u8, u8);

/// The colors the terminal reported. A color it did not report is None.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub ansi: [Option<Rgb>; 16],
    pub foreground: Option<Rgb>,
    pub background: Option<Rgb>,
}

impl Palette {
    /// The background is darker than the text on it. None until the terminal has reported both.
    fn is_dark(&self) -> Option<bool> {
        Some(brightness(self.background?) < brightness(self.foreground?))
    }
}

/// The first 8 colors of the terminal's palette. The next 8 have the same names after `bright_`.
const NAMES: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

/// Why a text or a number is no color.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "hiroen does not know the color {0}. It knows {names}, each also after bright_, the numbers \
     0 to 255 without quotes, and \"#rrggbb\" with six hexadecimal digits",
    names = NAMES.join(", ")
)]
pub struct UnknownColor(pub String);

/// Reads a color that the configuration has in quotes.
pub fn color(text: &str) -> Result<Color, UnknownColor> {
    let color = match text.strip_prefix('#') {
        Some(digits) => rgb(digits),
        None => named(text),
    };
    color.ok_or_else(|| UnknownColor(format!("{text:?}")))
}

fn named(text: &str) -> Option<Color> {
    let (first, name) = match text.strip_prefix("bright_") {
        Some(name) => (NAMES.len(), name),
        None => (0, text),
    };
    let index = first + NAMES.iter().position(|known| *known == name)?;
    Some(Color::Indexed(index as u8))
}

fn rgb(digits: &str) -> Option<Color> {
    // `from_str_radix` takes a sign too.
    if digits.len() != 6 || digits.starts_with('+') {
        return None;
    }
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = number.to_be_bytes();
    Some(Color::Rgb(red, green, blue))
}

/// The colors of a configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Colors {
    /// Starts with the standard colors, so that naming one of them in the file changes nothing.
    pub always: HashMap<Part, Color>,
    /// Only where the terminal has a dark background, and before those of `always`.
    pub dark: HashMap<Part, Color>,
    pub light: HashMap<Part, Color>,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            always: standard(),
            dark: HashMap::new(),
            light: HashMap::new(),
        }
    }
}

impl Colors {
    /// Whether hiroen has to know if the terminal is dark or light.
    pub fn need_the_background(&self) -> bool {
        !(self.dark.is_empty() && self.light.is_empty())
    }
}

pub struct Theme {
    /// Without a background that is neither set nor mixed. See [`mixed`].
    colors: HashMap<Part, Color>,
}

/// How far a background moves from the terminal's own toward another color. Fitted to the mock
/// on both Shigure palettes, where no channel is off by more than 13 of 255.
mod blend {
    /// Toward the foreground.
    pub const SELECTION_ON_DARK: f32 = 0.133;
    /// Toward yellow, because the mock's light selection is a warm cream, not a gray.
    pub const SELECTION_ON_LIGHT: f32 = 0.157;
    pub const ADDED: f32 = 0.10;
    pub const REMOVED: f32 = 0.128;
    pub const ADDED_WORDS: f32 = 0.33;
    pub const REMOVED_WORDS: f32 = 0.365;
}

impl Theme {
    /// The standard colors.
    pub fn new(palette: &Palette, shows_rgb: bool) -> Self {
        Self::with_colors(palette, shows_rgb, &Colors::default())
    }

    /// Only bold, dimmed, underlined and reversed text. It is not enough that crossterm leaves the
    /// colors out: it writes a reset in place of each one, which would end these too.
    pub fn without_colors() -> Self {
        Self {
            colors: HashMap::new(),
        }
    }

    pub fn with_colors(palette: &Palette, shows_rgb: bool, set: &Colors) -> Self {
        // For what `set` has only in a form that the terminal does not show.
        let mut colors = standard();
        if shows_rgb {
            colors.extend(mixed(palette).into_iter().flatten());
        }
        let own = palette
            .is_dark()
            .map(|is_dark| if is_dark { &set.dark } else { &set.light });
        for layer in [Some(&set.always), own].into_iter().flatten() {
            let is_shown = |color: &Color| shows_rgb || !matches!(color, Color::Rgb(..));
            colors.extend(layer.iter().filter(|(_, color)| is_shown(color)));
        }
        Self { colors }
    }

    pub fn text(&self, role: Role) -> Style {
        let style = match role {
            Role::Strong | Role::Heading => Style::new().add_modifier(Modifier::BOLD),
            Role::Frame => Style::new().add_modifier(Modifier::DIM),
            _ => Style::new(),
        };
        match self.colors.get(&Part::Text(role)) {
            Some(color) => style.fg(*color),
            None => style,
        }
    }

    /// The background of a whole row. A selected diff line keeps its tint, as in the mock.
    pub fn row(&self, tint: Option<Tint>, selected: bool) -> Style {
        let line = tint.and_then(|tint| self.background(Background::Line(tint)));
        match line {
            Some(line) => line,
            None if selected => self.selection(),
            None => Style::new(),
        }
    }

    fn selection(&self) -> Style {
        let reversed = Style::new().add_modifier(Modifier::REVERSED);
        self.background(Background::Selection).unwrap_or(reversed)
    }

    fn background(&self, background: Background) -> Option<Style> {
        let color = self.colors.get(&Part::Background(background))?;
        Some(Style::new().bg(*color))
    }

    /// The line number of a selected line whose tint leaves no room for the selection.
    pub fn selected_number(&self) -> Style {
        let style = self.selection().fg(Color::Reset);
        style.add_modifier(Modifier::BOLD)
    }

    pub fn changed_words(&self, tint: Tint) -> Style {
        let underlined = Style::new().add_modifier(Modifier::UNDERLINED);
        self.background(Background::Words(tint))
            .unwrap_or(underlined)
    }
}

/// The backgrounds from the terminal's own colors. None when it has not reported all they need.
fn mixed(palette: &Palette) -> Option<[(Part, Color); 5]> {
    let background = palette.background?;
    let foreground = palette.foreground?;
    let [_, red, green, yellow, ..] = palette.ansi;
    let (red, green, yellow) = (red?, green?, yellow?);
    let selection = if palette.is_dark()? {
        mix(background, foreground, blend::SELECTION_ON_DARK)
    } else {
        mix(background, yellow, blend::SELECTION_ON_LIGHT)
    };
    let toward = |color, ratio| mix(background, color, ratio);
    let backgrounds = [
        (Background::Selection, selection),
        (Background::Line(Tint::Added), toward(green, blend::ADDED)),
        (Background::Line(Tint::Removed), toward(red, blend::REMOVED)),
        (
            Background::Words(Tint::Added),
            toward(green, blend::ADDED_WORDS),
        ),
        (
            Background::Words(Tint::Removed),
            toward(red, blend::REMOVED_WORDS),
        ),
    ];
    Some(backgrounds.map(|(background, color)| (Part::Background(background), color)))
}

fn mix(from: Rgb, toward: Rgb, ratio: f32) -> Color {
    let channel = |from: u8, toward: u8| {
        let (from, toward) = (f32::from(from), f32::from(toward));
        (from + (toward - from) * ratio).round() as u8
    };
    Color::Rgb(
        channel(from.0, toward.0),
        channel(from.1, toward.1),
        channel(from.2, toward.2),
    )
}

fn brightness((red, green, blue): Rgb) -> u32 {
    2 * u32::from(red) + 5 * u32::from(green) + u32::from(blue)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(hex: u32) -> Rgb {
        let [_, red, green, blue] = hex.to_be_bytes();
        (red, green, blue)
    }

    /// The parts of `~/dotfiles/.config/rex/themes/shigure-*` that the blends use.
    fn palette(red: u32, green: u32, yellow: u32, foreground: u32, background: u32) -> Palette {
        let mut palette = Palette {
            foreground: Some(rgb(foreground)),
            background: Some(rgb(background)),
            ..Palette::default()
        };
        palette.ansi[1] = Some(rgb(red));
        palette.ansi[2] = Some(rgb(green));
        palette.ansi[3] = Some(rgb(yellow));
        palette
    }

    fn shigure_dark() -> Palette {
        palette(0xe8534f, 0x8dba74, 0xd9a93c, 0xf2e6c8, 0x1a1a1a)
    }

    fn shigure_light() -> Palette {
        palette(0xd62828, 0x4a7a30, 0x94650a, 0x1a1a1a, 0xfafaf5)
    }

    fn assert_near(style: Style, mock: u32, what: &str) {
        let Some(Color::Rgb(red, green, blue)) = style.bg else {
            panic!("{what} has no RGB background: {style:?}");
        };
        let mock = rgb(mock);
        let distance = [(red, mock.0), (green, mock.1), (blue, mock.2)]
            .map(|(ours, theirs)| ours.abs_diff(theirs));
        assert!(
            distance.iter().all(|channel| *channel <= 13),
            "{what} is {:?}, the mock has {mock:?}",
            (red, green, blue)
        );
    }

    #[test]
    fn backgrounds_come_out_close_to_the_mock_on_both_shigure_palettes() {
        for (name, palette, [selection, added, removed, added_words, removed_words]) in [
            (
                "dark",
                shigure_dark(),
                [0x3a3230, 0x22301d, 0x3a2020, 0x3d5a30, 0x6e2c2a],
            ),
            (
                "light",
                shigure_light(),
                [0xf2e6c8, 0xe6f0dc, 0xfbe3df, 0xbfdca8, 0xf3b6ae],
            ),
        ] {
            let theme = Theme::new(&palette, true);
            assert_near(
                theme.row(None, true),
                selection,
                &format!("{name} selection"),
            );
            assert_near(
                theme.row(Some(Tint::Added), false),
                added,
                &format!("{name} added"),
            );
            assert_near(
                theme.row(Some(Tint::Removed), false),
                removed,
                &format!("{name} removed"),
            );
            assert_near(
                theme.changed_words(Tint::Added),
                added_words,
                &format!("{name} added words"),
            );
            assert_near(
                theme.changed_words(Tint::Removed),
                removed_words,
                &format!("{name} removed words"),
            );
        }
    }

    #[test]
    fn a_selected_diff_line_keeps_its_tint() {
        let theme = Theme::new(&shigure_dark(), true);
        for tint in [Tint::Added, Tint::Removed] {
            assert_eq!(theme.row(Some(tint), true), theme.row(Some(tint), false));
        }
    }

    #[test]
    fn without_rgb_or_a_known_background_no_color_is_blended() {
        let unknown_background = Palette {
            background: None,
            ..shigure_dark()
        };
        for theme in [
            Theme::new(&shigure_dark(), false),
            Theme::new(&unknown_background, true),
        ] {
            for tint in [None, Some(Tint::Added), Some(Tint::Removed)] {
                assert_eq!(theme.row(tint, false), Style::new());
                assert_eq!(
                    theme.row(tint, true),
                    Style::new().add_modifier(Modifier::REVERSED)
                );
            }
            assert_eq!(
                theme.changed_words(Tint::Added),
                Style::new().add_modifier(Modifier::UNDERLINED)
            );
        }
    }

    #[test]
    fn text_uses_the_colors_of_the_terminal() {
        let theme = Theme::new(&shigure_dark(), true);
        for (role, color) in [
            (Role::Dim, 8),
            (Role::Removed, 1),
            (Role::Added, 2),
            (Role::Heading, 3),
            (Role::Modified, 4),
            (Role::Renamed, 5),
            (Role::Staged, 6),
            (Role::Syntax(Syntax::Comment), 8),
        ] {
            assert_eq!(theme.text(role).fg, Some(Color::Indexed(color)), "{role:?}");
        }
        assert_eq!(theme.text(Role::Plain), Style::new());
    }

    #[test]
    fn a_color_has_a_name_or_six_digits() {
        for (text, expected) in [
            ("black", Color::Indexed(0)),
            ("red", Color::Indexed(1)),
            ("green", Color::Indexed(2)),
            ("yellow", Color::Indexed(3)),
            ("blue", Color::Indexed(4)),
            ("magenta", Color::Indexed(5)),
            ("cyan", Color::Indexed(6)),
            ("white", Color::Indexed(7)),
            ("bright_black", Color::Indexed(8)),
            ("bright_red", Color::Indexed(9)),
            ("bright_green", Color::Indexed(10)),
            ("bright_yellow", Color::Indexed(11)),
            ("bright_blue", Color::Indexed(12)),
            ("bright_magenta", Color::Indexed(13)),
            ("bright_cyan", Color::Indexed(14)),
            ("bright_white", Color::Indexed(15)),
            ("#d9a93c", Color::Rgb(0xd9, 0xa9, 0x3c)),
            ("#D9A93C", Color::Rgb(0xd9, 0xa9, 0x3c)),
            ("#000000", Color::Rgb(0, 0, 0)),
        ] {
            assert_eq!(color(text), Ok(expected), "{text}");
        }
    }

    #[test]
    fn a_color_has_no_other_form() {
        for text in [
            "",
            "Green",
            "GREEN",
            "grey",
            " red",
            "bright",
            "bright_",
            "bright red",
            "bright-red",
            "bright_bright_red",
            "28",
            "#",
            "#fff",
            "#12345",
            "#1234567",
            "#12345678",
            "#12345g",
            "#+12345",
            "#日本",
            "12345a",
            "0x12345a",
            "rgb(1, 2, 3)",
        ] {
            let unknown = Err(UnknownColor(format!("{text:?}")));
            assert_eq!(color(text), unknown, "{text:?}");
        }
    }

    fn parts(colors: &[(&str, Color)]) -> HashMap<Part, Color> {
        let part = |name| Part::named(name).unwrap();
        colors
            .iter()
            .map(|(name, color)| (part(name), *color))
            .collect()
    }

    /// `[colors]` with these.
    fn always(colors: &[(&str, Color)]) -> Colors {
        Colors {
            always: parts(colors),
            ..Colors::default()
        }
    }

    #[test]
    fn a_set_color_changes_the_color_of_a_text_and_nothing_else() {
        let colors = always(&[
            ("added", Color::Indexed(28)),
            ("heading", Color::Indexed(9)),
            ("frame", Color::Rgb(1, 2, 3)),
        ]);
        let theme = Theme::with_colors(&shigure_dark(), true, &colors);
        let style = Style::new();
        for (role, expected) in [
            (Role::Added, style.fg(Color::Indexed(28))),
            (Role::Heading, style.fg(Color::Indexed(9)).bold()),
            (Role::Frame, style.fg(Color::Rgb(1, 2, 3)).dim()),
            (Role::Current, style.fg(Color::Indexed(2))),
            (Role::Strong, style.bold()),
        ] {
            assert_eq!(theme.text(role), expected, "{role:?}");
        }
    }

    #[test]
    fn each_name_is_that_of_the_text_it_colors() {
        for (name, role) in [
            ("dim", Role::Dim),
            ("heading", Role::Heading),
            ("hunk", Role::Hunk),
            ("frame", Role::Frame),
            ("selection_bar", Role::Bar),
            ("line_number", Role::LineNumber),
            ("added", Role::Added),
            ("removed", Role::Removed),
            ("modified", Role::Modified),
            ("renamed", Role::Renamed),
            ("staged", Role::Staged),
            ("merge_commit", Role::MergeCommit),
            ("current", Role::Current),
            ("local_branch", Role::LocalRef),
            ("remote_branch", Role::RemoteRef),
            ("tag", Role::TagRef),
            ("error", Role::Error),
            ("syntax_comment", Role::Syntax(Syntax::Comment)),
            ("syntax_string", Role::Syntax(Syntax::String)),
            ("syntax_type", Role::Syntax(Syntax::Type)),
            ("syntax_function", Role::Syntax(Syntax::Function)),
            ("syntax_keyword", Role::Syntax(Syntax::Keyword)),
            ("syntax_constant", Role::Syntax(Syntax::Constant)),
        ] {
            let set = Color::Indexed(200);
            let theme = Theme::with_colors(&shigure_dark(), true, &always(&[(name, set)]));
            assert_eq!(theme.text(role).fg, Some(set), "{name}");
        }
    }

    /// The color of added text on a dark background, on a light one, and in a terminal that has
    /// told only one of the two colors that decide it.
    fn added_on_each_background(colors: &Colors) -> [Option<Color>; 4] {
        let no_foreground = Palette {
            foreground: None,
            ..shigure_dark()
        };
        let no_background = Palette {
            background: None,
            ..shigure_dark()
        };
        [
            shigure_dark(),
            shigure_light(),
            no_foreground,
            no_background,
        ]
        .map(|palette| Theme::with_colors(&palette, true, colors))
        .map(|theme| theme.text(Role::Added).fg)
    }

    #[test]
    fn the_section_of_the_background_comes_before_the_one_for_all() {
        let color = |index| Some(Color::Indexed(index));
        let mut colors = Colors {
            always: parts(&[("added", Color::Indexed(20))]),
            dark: parts(&[("added", Color::Indexed(21))]),
            light: parts(&[("added", Color::Indexed(22))]),
        };
        let found = added_on_each_background(&colors);
        assert_eq!(found, [color(21), color(22), color(20), color(20)]);
        colors.always.clear();
        let found = added_on_each_background(&colors);
        assert_eq!(found, [color(21), color(22), color(2), color(2)]);
        colors.dark.clear();
        let found = added_on_each_background(&colors);
        assert_eq!(found, [color(2), color(22), color(2), color(2)]);
    }

    /// Such a terminal shows no text, but one of the two sections has to apply.
    #[test]
    fn a_background_as_bright_as_the_text_counts_as_light() {
        let gray = Palette {
            foreground: Some((128, 128, 128)),
            background: Some((128, 128, 128)),
            ..shigure_dark()
        };
        let colors = Colors {
            dark: parts(&[("added", Color::Indexed(21))]),
            light: parts(&[("added", Color::Indexed(22))]),
            ..Colors::default()
        };
        let theme = Theme::with_colors(&gray, true, &colors);
        assert_eq!(theme.text(Role::Added).fg, Some(Color::Indexed(22)));
    }

    #[test]
    fn an_rgb_color_counts_only_where_the_terminal_shows_it() {
        let purple = Color::Rgb(128, 0, 128);
        let colors = Colors {
            always: parts(&[
                ("added", Color::Indexed(20)),
                ("removed", purple),
                ("tag", purple),
            ]),
            dark: parts(&[("added", purple), ("tag", Color::Indexed(21))]),
            light: HashMap::new(),
        };
        for (shows_rgb, added, removed) in [
            (true, purple, purple),
            (false, Color::Indexed(20), Color::Indexed(1)),
        ] {
            let theme = Theme::with_colors(&shigure_dark(), shows_rgb, &colors);
            assert_eq!(theme.text(Role::Added).fg, Some(added));
            assert_eq!(theme.text(Role::Removed).fg, Some(removed));
            assert_eq!(theme.text(Role::TagRef).fg, Some(Color::Indexed(21)));
        }
    }

    /// Everything that a background changes, by the name of the background.
    fn backgrounds(theme: &Theme) -> [(&'static str, Style); 5] {
        [
            ("selection_background", theme.row(None, true)),
            ("added_background", theme.row(Some(Tint::Added), false)),
            ("removed_background", theme.row(Some(Tint::Removed), false)),
            ("added_words_background", theme.changed_words(Tint::Added)),
            (
                "removed_words_background",
                theme.changed_words(Tint::Removed),
            ),
        ]
    }

    #[test]
    fn each_background_is_set_on_its_own() {
        for (palette, shows_rgb) in [(shigure_dark(), true), (Palette::default(), false)] {
            let standard = backgrounds(&Theme::new(&palette, shows_rgb));
            for (set, _) in standard {
                let colors = always(&[(set, Color::Indexed(4))]);
                let theme = Theme::with_colors(&palette, shows_rgb, &colors);
                for ((name, now), (_, before)) in backgrounds(&theme).into_iter().zip(standard) {
                    let expected = if name == set {
                        Style::new().bg(Color::Indexed(4))
                    } else {
                        before
                    };
                    assert_eq!(now, expected, "{name} with {set}, RGB: {shows_rgb}");
                }
            }
        }
    }

    /// A selected line of each kind, and its number.
    fn selected_diff_line(colors: &[(&str, Color)]) -> [Style; 3] {
        let theme = Theme::with_colors(&Palette::default(), false, &always(colors));
        [
            theme.row(Some(Tint::Added), true),
            theme.row(Some(Tint::Removed), true),
            theme.selected_number(),
        ]
    }

    #[test]
    fn a_selected_diff_line_without_a_background_takes_the_selection() {
        let blue = Style::new().bg(Color::Indexed(4));
        let reversed = Style::new().reversed();
        let number = |style: Style| style.fg(Color::Reset).bold();
        let selection = ("selection_background", Color::Indexed(4));
        let added = ("added_background", Color::Indexed(22));
        let green = Style::new().bg(Color::Indexed(22));
        for (colors, expected) in [
            (&[][..], [reversed, reversed, number(reversed)]),
            (&[selection], [blue, blue, number(blue)]),
            (&[added], [green, reversed, number(reversed)]),
            (&[added, selection], [green, blue, number(blue)]),
        ] {
            assert_eq!(selected_diff_line(colors), expected, "{colors:?}");
        }
    }
}
