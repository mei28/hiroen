//! Color roles. The only place that names colors.

use ratatui::style::{Color, Modifier, Style};

use crate::model::Syntax;

/// What a piece of text is. [`Theme::text`] decides how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Added,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Background {
    Selection,
    /// Of a whole line of a diff.
    Line(Tint),
    /// Of the words in it that changed.
    Words(Tint),
}

/// What has a color of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Text(Role),
    Background(Background),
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

fn standard(part: Part) -> Option<Color> {
    let (.., index) = PARTS.iter().find(|(_, known, _)| *known == part)?;
    index.map(Color::Indexed)
}

pub type Rgb = (u8, u8, u8);

/// The colors the terminal reported. A color it did not report is None.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub ansi: [Option<Rgb>; 16],
    pub foreground: Option<Rgb>,
    pub background: Option<Rgb>,
}

pub struct Theme {
    /// None when the terminal's colors are unknown or it cannot show RGB.
    backgrounds: Option<Backgrounds>,
}

struct Backgrounds {
    selection: Color,
    added: Color,
    removed: Color,
    added_words: Color,
    removed_words: Color,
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
    pub fn new(palette: &Palette, shows_rgb: bool) -> Self {
        let backgrounds = if shows_rgb {
            Backgrounds::blend(palette)
        } else {
            None
        };
        Self { backgrounds }
    }

    pub fn text(&self, role: Role) -> Style {
        let style = match role {
            Role::Strong | Role::Heading => Style::new().add_modifier(Modifier::BOLD),
            Role::Frame => Style::new().add_modifier(Modifier::DIM),
            _ => Style::new(),
        };
        match standard(Part::Text(role)) {
            Some(color) => style.fg(color),
            None => style,
        }
    }

    /// The background of a whole row. A selected diff line keeps its tint, as in the mock.
    pub fn row(&self, tint: Option<Tint>, selected: bool) -> Style {
        match (&self.backgrounds, tint) {
            (Some(backgrounds), Some(Tint::Added)) => Style::new().bg(backgrounds.added),
            (Some(backgrounds), Some(Tint::Removed)) => Style::new().bg(backgrounds.removed),
            (Some(backgrounds), None) if selected => Style::new().bg(backgrounds.selection),
            (None, _) if selected => Style::new().add_modifier(Modifier::REVERSED),
            _ => Style::new(),
        }
    }

    /// The line number of a selected line whose tint leaves no room for the selection.
    pub fn selected_number(&self) -> Style {
        let style = self.row(None, true).fg(Color::Reset);
        style.add_modifier(Modifier::BOLD)
    }

    pub fn changed_words(&self, tint: Tint) -> Style {
        match (&self.backgrounds, tint) {
            (Some(backgrounds), Tint::Added) => Style::new().bg(backgrounds.added_words),
            (Some(backgrounds), Tint::Removed) => Style::new().bg(backgrounds.removed_words),
            (None, _) => Style::new().add_modifier(Modifier::UNDERLINED),
        }
    }
}

impl Backgrounds {
    fn blend(palette: &Palette) -> Option<Self> {
        let background = palette.background?;
        let foreground = palette.foreground?;
        let [_, red, green, yellow, ..] = palette.ansi;
        let (red, green, yellow) = (red?, green?, yellow?);
        let selection = if brightness(background) < brightness(foreground) {
            mix(background, foreground, blend::SELECTION_ON_DARK)
        } else {
            mix(background, yellow, blend::SELECTION_ON_LIGHT)
        };
        Some(Self {
            selection,
            added: mix(background, green, blend::ADDED),
            removed: mix(background, red, blend::REMOVED),
            added_words: mix(background, green, blend::ADDED_WORDS),
            removed_words: mix(background, red, blend::REMOVED_WORDS),
        })
    }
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
}
