//! The configuration file: where it is and what it says. The only place that knows TOML.

use std::{
    collections::HashMap,
    ffi::OsString,
    fmt, fs,
    io::ErrorKind,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::Duration,
};

use ratatui::style::Color;
use toml::{
    Spanned,
    de::{DeInteger, DeString, DeTable, DeValue, Error},
};

use crate::{
    keys::{Key, KeyError, Keys},
    model::RECENT_COMMITS,
    theme::{self, Colors, Part, UnknownColor},
};

/// What a person can set. The default is hiroen without a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub keys: Keys,
    /// None leaves out every color, those of the terminal included.
    pub colors: Option<Colors>,
    /// How many commits the first screen lists.
    pub recent_commits: usize,
    /// The least time between two refreshes. An expensive one is followed by a longer wait.
    pub refresh_every: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            keys: Keys::default(),
            colors: Some(Colors::default()),
            recent_commits: RECENT_COMMITS,
            refresh_every: Duration::from_secs(5),
        }
    }
}

/// Where the file is. None when neither variable of the environment names a folder. A folder that
/// is not absolute does not count: the file would then depend on where hiroen is started.
pub fn path(xdg_config_home: Option<OsString>, home: Option<&Path>) -> Option<PathBuf> {
    let folders = [
        xdg_config_home.map(PathBuf::from),
        home.map(|home| home.join(".config")),
    ];
    let folder = folders.into_iter().flatten().find(|f| f.is_absolute())?;
    Some(folder.join("hiroen/config.toml"))
}

/// Why there is no configuration, with the file and, if it is about one, the line.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub struct ConfigError {
    path: PathBuf,
    line: Option<usize>,
    reason: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:", self.path.display())?;
        if let Some(line) = self.line {
            write!(f, "{line}:")?;
        }
        write!(f, " {}", self.reason)
    }
}

/// Reads the file. Without one, hiroen has its standard configuration.
pub fn read(path: &Path) -> Result<Config, ConfigError> {
    // Nobody has set anything up for hiroen where it does not see its folder: in a home without
    // one, in one that is no folder such as /dev/null, or in one of somebody else.
    let folder = path.parent();
    if folder.is_none_or(|folder| folder.symlink_metadata().is_err()) {
        return Ok(Config::default());
    }
    let error = |path: &Path, line, reason| ConfigError {
        path: path.to_owned(),
        line,
        reason,
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(cause) if cause.kind() == ErrorKind::NotFound => {
            return match broken_link(path) {
                None => Ok(Config::default()),
                Some(link) => Err(error(link, None, "this link leads to nothing".into())),
            };
        }
        Err(cause) => return Err(error(path, None, cause.to_string())),
    };
    let config = text(&bytes).and_then(parse);
    config.map_err(|Mistake { at, reason }| {
        let line = at.map(|at| line(&bytes, at));
        error(path, line, reason)
    })
}

/// The link that makes the file missing: the file itself or hiroen's folder. Reading it gives the
/// same error as when there never was a file, but here someone has made one.
fn broken_link(path: &Path) -> Option<&Path> {
    let mut own = path.ancestors().take(2);
    own.find(|path| path.is_symlink() && !path.exists())
}

/// What is wrong in the file, and at which of its bytes.
#[derive(Debug, PartialEq, Eq)]
struct Mistake {
    at: Option<usize>,
    reason: String,
}

/// The number of the line with this byte. A mistake can also be at the very end, where something is
/// missing, and that counts as the last line.
fn line(text: &[u8], at: usize) -> usize {
    let before = at.min(text.len().saturating_sub(1));
    let ends = text[..before].iter().filter(|byte| **byte == b'\n');
    1 + ends.count()
}

/// A mistake at this place of the file.
fn wrong<T>(place: &Spanned<T>, reason: impl ToString) -> Mistake {
    Mistake {
        at: Some(place.span().start),
        reason: reason.to_string(),
    }
}

/// The entries as they stand in the file. The table sorts them by name.
fn in_order<'t, 'i>(
    table: &'t DeTable<'i>,
) -> Vec<(&'t Spanned<DeString<'i>>, &'t Spanned<DeValue<'i>>)> {
    let mut entries: Vec<_> = table.iter().collect();
    entries.sort_by_key(|(name, _)| name.span().start);
    entries
}

fn text(bytes: &[u8]) -> Result<&str, Mistake> {
    str::from_utf8(bytes).map_err(|error| Mistake {
        at: Some(error.valid_up_to()),
        reason: "this is not UTF-8".into(),
    })
}

fn parse(text: &str) -> Result<Config, Mistake> {
    let (file, errors) = DeTable::parse_recoverable(text);
    // A name that is there twice is found after all other errors, wherever it is. Of two errors at
    // the same place the later one is the cause: a quote that is missing hides the bracket after it.
    let place = |error: &Error| error.span().map(|span| span.start);
    if let Some(error) = errors.iter().rev().min_by_key(|error| place(error)) {
        let at = place(error);
        let reason = if at.is_some_and(|at| is_in_a_bare_value(text, at)) {
            // The parser guesses what was meant, such as `false` for `ff0000`.
            r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##
        } else {
            error.message()
        };
        return Err(Mistake {
            at,
            reason: reason.to_owned(),
        });
    }
    let mut config = Config::default();
    let sections = in_order(file.get_ref()).into_iter();
    first_of(sections.map(|(name, value)| read_section(name, value, &mut config)))?;
    Ok(config)
}

/// Whether this place is behind the `=` of its line, and what stands there opens no quote and no
/// bracket.
fn is_in_a_bare_value(text: &str, at: usize) -> bool {
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let line = text[start..].lines().next().unwrap_or_default();
    line.split_once('=').is_some_and(|(name, value)| {
        start + name.len() < at && !value.trim_start().starts_with(['"', '\'', '[', '{'])
    })
}

/// The mistake that is highest in the file. A table can have a part far below the rest of it, as
/// `[colors.dark]` can be, with a mistake of something else in between.
fn first_of(results: impl Iterator<Item = Result<(), Mistake>>) -> Result<(), Mistake> {
    let mistakes = results.filter_map(Result::err);
    mistakes
        .min_by_key(|mistake| mistake.at)
        .map_or(Ok(()), Err)
}

fn read_section(
    name: &Spanned<DeString>,
    value: &Spanned<DeValue>,
    config: &mut Config,
) -> Result<(), Mistake> {
    match name.get_ref().as_ref() {
        "keys" => config.keys = keys(value)?,
        "colors" => config.colors = Some(colors(value)?),
        "overview" => overview(value, config)?,
        "refresh" => refresh(value, config)?,
        other => {
            let reason =
                format!("hiroen has no section {other:?}, only keys, colors, overview, refresh");
            return Err(wrong(name, reason));
        }
    }
    Ok(())
}

/// The section with this name, which holds such `entries`.
fn section<'t, 'i>(
    name: &str,
    value: &'t Spanned<DeValue<'i>>,
    entries: &str,
) -> Result<&'t DeTable<'i>, Mistake> {
    let table = value.get_ref().as_table();
    table.ok_or_else(|| {
        let reason =
            format!("{name} has to be a section, write [{name}] and the {entries} below it");
        wrong(value, reason)
    })
}

/// `[keys]`, which has a list of keys for each action it names.
fn keys(value: &Spanned<DeValue>) -> Result<Keys, Mistake> {
    let mut keys = Keys::default();
    let mut given: Vec<(Key, &str)> = vec![];
    for (name, value) in in_order(section("keys", value, "actions")?) {
        let Some(action) = Keys::action_named(name.get_ref()) else {
            let known = Keys::action_names().collect::<Vec<_>>().join(", ");
            let reason = format!("hiroen has no action {:?}, only {known}", name.get_ref());
            return Err(wrong(name, reason));
        };
        let name = name.get_ref();
        let Some(list) = value.get_ref().as_array() else {
            let reason = format!(r#"{name} has to be a list of keys, such as ["a", "ctrl+b"]"#);
            return Err(wrong(value, reason));
        };
        let mut own = vec![];
        for entry in list {
            let text = string(entry)?;
            let key = text
                .parse()
                .map_err(|error: KeyError| wrong(entry, error))?;
            if let Some((_, owner)) = given.iter().find(|(known, _)| *known == key) {
                let reason = format!("{text:?} is already a key of {owner}");
                return Err(wrong(entry, reason));
            }
            given.push((key, name));
            own.push(key);
        }
        keys.bind(action, &own);
    }
    Ok(keys)
}

fn string<'t>(entry: &'t Spanned<DeValue>) -> Result<&'t str, Mistake> {
    let text = entry.get_ref().as_str();
    text.ok_or_else(|| wrong(entry, r#"a key has to be a text in quotes, such as "a""#))
}

/// `[colors]`, which has a color for each part of the screen it names, and in it the same for a
/// dark and for a light background.
fn colors(value: &Spanned<DeValue>) -> Result<Colors, Mistake> {
    let mut colors = Colors::default();
    let entries = in_order(section("colors", value, "colors")?).into_iter();
    first_of(entries.map(|(name, value)| {
        match name.get_ref().as_ref() {
            "dark" => colors.dark = colors_on("colors.dark", value)?,
            "light" => colors.light = colors_on("colors.light", value)?,
            _ => {
                let part = part(name, ", and the sections dark and light")?;
                colors.always.insert(part, color(value)?);
            }
        }
        Ok(())
    }))?;
    Ok(colors)
}

/// The colors for one kind of background.
fn colors_on(name: &str, value: &Spanned<DeValue>) -> Result<HashMap<Part, Color>, Mistake> {
    let colors = in_order(section(name, value, "colors")?).into_iter();
    colors
        .map(|(name, value)| Ok((part(name, "")?, color(value)?)))
        .collect()
}

/// `also` is what else the section can have.
fn part(name: &Spanned<DeString>, also: &str) -> Result<Part, Mistake> {
    Part::named(name.get_ref()).ok_or_else(|| {
        let known = Part::names().collect::<Vec<_>>().join(", ");
        let written = name.get_ref();
        let reason = format!("hiroen has no color for {written:?}, only for {known}{also}");
        wrong(name, reason)
    })
}

fn color(value: &Spanned<DeValue>) -> Result<Color, Mistake> {
    let color = match value.get_ref() {
        DeValue::String(text) => theme::color(text),
        DeValue::Integer(written) => match number(written) {
            Some(index) => Ok(Color::Indexed(index)),
            None => Err(UnknownColor(written.to_string())),
        },
        _ => {
            let reason = "a color has to be a name, a number or six digits, such as \"green\", 28 \
                          or \"#8dba74\"";
            return Err(wrong(value, reason));
        }
    };
    color.map_err(|error| wrong(value, error))
}

/// `[overview]`, the first screen.
fn overview(value: &Spanned<DeValue>, config: &mut Config) -> Result<(), Mistake> {
    for (name, value) in in_order(section("overview", value, "settings")?) {
        match name.get_ref().as_ref() {
            "commits" => {
                let what = "commits has to be a whole number";
                config.recent_commits = whole_number(value, what, 1..=100)?;
            }
            _ => return Err(no_setting(name, "overview", "commits")),
        }
    }
    Ok(())
}

/// `[refresh]`, when hiroen reads again without being asked.
fn refresh(value: &Spanned<DeValue>, config: &mut Config) -> Result<(), Mistake> {
    for (name, value) in in_order(section("refresh", value, "settings")?) {
        match name.get_ref().as_ref() {
            "interval" => {
                let what = "interval has to be a whole number of seconds";
                config.refresh_every = Duration::from_secs(whole_number(value, what, 1..=3600)?);
            }
            _ => return Err(no_setting(name, "refresh", "interval")),
        }
    }
    Ok(())
}

/// `known` is what this section can have.
fn no_setting(name: &Spanned<DeString>, section: &str, known: &str) -> Mistake {
    let written = name.get_ref();
    let reason = format!("hiroen has no setting {written:?} in {section}, only {known}");
    wrong(name, reason)
}

/// `what` says what the setting has to be, without the range.
fn whole_number<T>(
    value: &Spanned<DeValue>,
    what: &str,
    range: RangeInclusive<T>,
) -> Result<T, Mistake>
where
    T: TryFrom<i64> + PartialOrd + fmt::Display,
{
    let number = value.get_ref().as_integer().and_then(number);
    let number = number.filter(|number| range.contains(number));
    number.ok_or_else(|| {
        let (from, to) = range.into_inner();
        wrong(value, format!("{what} from {from} to {to}, without quotes"))
    })
}

/// None when the number does not fit.
fn number<T: TryFrom<i64>>(written: &DeInteger) -> Option<T> {
    let number = i64::from_str_radix(written.as_str(), written.radix()).ok()?;
    T::try_from(number).ok()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use ratatui::{
        crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
        style::Color,
    };
    use tempfile::TempDir;

    use super::*;
    use crate::app::Action;

    /// What a key does with this configuration.
    fn press(text: &str, code: KeyCode, modifiers: KeyModifiers) -> Option<Action> {
        let config = parse(text).unwrap();
        config.keys.action(&KeyEvent::new(code, modifiers))
    }

    fn press_character(text: &str, character: char) -> Option<Action> {
        press(text, KeyCode::Char(character), KeyModifiers::NONE)
    }

    #[test]
    fn the_file_is_below_the_configuration_folder_of_the_person() {
        let path = |xdg: Option<&str>, home: Option<&str>| {
            let found = path(xdg.map(Into::into), home.map(Path::new));
            found.map(|path| path.to_str().unwrap().to_owned())
        };
        let at_home = Some("/home/mei/.config/hiroen/config.toml".to_owned());
        let home = Some("/home/mei");
        assert_eq!(path(None, home), at_home);
        let elsewhere = Some("/etc/mine/hiroen/config.toml".to_owned());
        assert_eq!(path(Some("/etc/mine"), home), elsewhere);
        assert_eq!(path(Some("/etc/mine"), None), elsewhere);
        // The XDG specification tells programs to ignore these.
        assert_eq!(path(Some(""), home), at_home);
        assert_eq!(path(Some("mine"), home), at_home);
        // hiroen must not read a file of the folder it is started in.
        assert_eq!(path(None, Some("")), None);
        assert_eq!(path(None, None), None);
    }

    #[test]
    fn a_missing_file_is_the_standard_configuration() {
        let directory = TempDir::new().unwrap();
        let folder = directory.path();
        assert_eq!(read(&folder.join("config.toml")), Ok(Config::default()));
        let deeper = folder.join("hiroen/config.toml");
        assert_eq!(read(&deeper), Ok(Config::default()), "nor its folder");
    }

    /// Such a home is the one of a service, or what `sudo -u` leaves of another person's.
    #[test]
    fn a_folder_that_hiroen_cannot_look_into_holds_no_file() {
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        fs::write(root.join("plain"), "").unwrap();
        symlink(root.join("gone"), root.join("link")).unwrap();
        for folder in ["plain", "link", &"long".repeat(100)] {
            let path = root.join(folder).join("hiroen/config.toml");
            assert_eq!(read(&path), Ok(Config::default()), "{folder}");
        }
    }

    /// hiroen's own folder is there, so someone wanted to say something with it.
    #[test]
    fn a_plain_file_in_place_of_the_folder_is_an_error() {
        let directory = TempDir::new().unwrap();
        let folder = directory.path().join("hiroen");
        fs::write(&folder, "[keys]\n").unwrap();
        let path = folder.join("config.toml");
        let message = read(&path).unwrap_err().to_string();
        let start = format!("{}: Not a directory", path.display());
        assert!(message.starts_with(&start), "{message}");
    }

    /// The file or its folder is often a link into a repository of settings, which can move.
    #[test]
    fn a_link_to_nothing_is_not_a_missing_file() {
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        let file = root.join("config.toml");
        symlink(root.join("gone.toml"), &file).unwrap();
        let folder = root.join("hiroen");
        symlink(root.join("gone"), &folder).unwrap();
        for (path, link) in [(&file, &file), (&folder.join("config.toml"), &folder)] {
            let message = format!("{}: this link leads to nothing", link.display());
            assert_eq!(read(path).unwrap_err().to_string(), message);
        }

        fs::create_dir(root.join("gone")).unwrap();
        let path = folder.join("config.toml");
        assert_eq!(read(&path), Ok(Config::default()), "a folder without it");
        fs::write(root.join("gone/config.toml"), "[keys]\ndown = []\n").unwrap();
        assert_ne!(read(&path), Ok(Config::default()), "through the link");
    }

    /// A folder in its place cannot be read by anyone, not even by root.
    #[test]
    fn a_file_that_cannot_be_read_is_an_error_without_a_line() {
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("config.toml");
        fs::create_dir(&path).unwrap();
        let message = read(&path).unwrap_err().to_string();
        let start = format!("{}: Is a directory", path.display());
        assert!(message.starts_with(&start), "{message}");
    }

    #[test]
    fn an_action_in_the_file_has_the_keys_of_its_line_and_no_others() {
        let text = r#"
            [keys]
            down = ["down", "ctrl+n"]
        "#;
        let down = Some(Action::Down);
        let control = KeyModifiers::CONTROL;
        assert_eq!(press(text, KeyCode::Char('n'), control), down);
        assert_eq!(press(text, KeyCode::Down, KeyModifiers::NONE), down);
        assert_eq!(press_character(text, 'j'), None, "not in the line");
        assert_eq!(press_character(text, 'k'), Some(Action::Up), "not named");
    }

    #[test]
    fn a_key_in_the_file_leaves_the_action_that_had_it() {
        let text = r#"
            [keys]
            open = ["j"]
        "#;
        assert_eq!(press_character(text, 'j'), Some(Action::Open));
        assert_eq!(
            press(text, KeyCode::Down, KeyModifiers::NONE),
            Some(Action::Down),
            "it keeps its other key"
        );
        assert_eq!(press_character(text, 'l'), None, "open has only its line");
    }

    #[test]
    fn an_empty_list_leaves_an_action_without_a_key() {
        let text = "[keys]\nrefresh = []\nclose = []";
        assert_eq!(press_character(text, 'r'), None);
        assert_eq!(press_character(text, 'q'), None);
        assert_eq!(
            press_character(text, 'y'),
            Some(Action::Copy),
            "the rest stays"
        );
        let control = KeyModifiers::CONTROL;
        assert_eq!(
            press(text, KeyCode::Char('c'), control),
            Some(Action::Quit),
            "there is always a way out"
        );
    }

    #[test]
    fn a_file_that_says_nothing_is_the_standard() {
        for text in [
            "",
            "# nothing yet\n",
            "[keys]\n",
            "[keys]\n# down = [\"n\"]\n",
        ] {
            assert_eq!(parse(text), Ok(Config::default()), "{text:?}");
        }
    }

    #[test]
    fn shift_with_an_arrow_is_a_key_of_its_own_only_in_the_file() {
        let shift = KeyModifiers::SHIFT;
        let text = "[keys]\nlast = [\"shift+down\"]";
        assert_eq!(press(text, KeyCode::Down, shift), Some(Action::Last));
        let plain = KeyModifiers::NONE;
        assert_eq!(press(text, KeyCode::Down, plain), Some(Action::Down));
        assert_eq!(press(text, KeyCode::Up, shift), Some(Action::Up));
        assert_eq!(press(text, KeyCode::Char('G'), shift), None);
    }

    fn color_of(name: &str, colors: &HashMap<Part, Color>) -> Option<Color> {
        colors.get(&Part::named(name).unwrap()).copied()
    }

    #[test]
    fn a_color_in_the_file_is_a_name_a_number_or_six_digits() {
        let text = r##"
            [colors]
            added = "bright_green"
            heading = "#D9A93C"
            dim = 245
            tag = 0
            error = 255
            hunk = 0xc8
        "##;
        let colors = parse(text).unwrap().colors.unwrap().always;
        for (name, expected) in [
            ("added", Color::Indexed(10)),
            ("heading", Color::Rgb(0xd9, 0xa9, 0x3c)),
            ("dim", Color::Indexed(245)),
            ("tag", Color::Indexed(0)),
            ("error", Color::Indexed(255)),
            ("hunk", Color::Indexed(200)),
        ] {
            assert_eq!(color_of(name, &colors), Some(expected), "{name}");
        }
    }

    #[test]
    fn every_part_can_have_a_color_on_each_background() {
        let names: Vec<_> = Part::names().collect();
        assert_eq!(names.len(), 28);
        for name in names {
            let text = format!(
                "[colors]\n{name} = 20\n[colors.dark]\n{name} = 21\n[colors.light]\n{name} = 22"
            );
            let Colors {
                always,
                dark,
                light,
            } = parse(&text).unwrap().colors.unwrap();
            let colors = [always, dark, light].map(|colors| color_of(name, &colors));
            assert_eq!(
                colors,
                [20, 21, 22].map(|index| Some(Color::Indexed(index)))
            );
        }
    }

    #[test]
    fn the_commits_are_a_whole_number_from_1_to_100() {
        for (written, expected) in [
            ("1", 1),
            ("12", 12),
            ("+1_0", 10),
            ("0x10", 16),
            ("100", 100),
        ] {
            let config = parse(&format!("[overview]\ncommits = {written}")).unwrap();
            assert_eq!(config.recent_commits, expected, "{written}");
        }
    }

    #[test]
    fn the_interval_is_a_whole_number_of_seconds_up_to_an_hour() {
        for (written, expected) in [("1", 1), ("10", 10), ("3_600", 3600)] {
            let config = parse(&format!("[refresh]\ninterval = {written}")).unwrap();
            let expected = Duration::from_secs(expected);
            assert_eq!(config.refresh_every, expected, "{written}");
        }
    }

    #[test]
    fn a_section_that_says_nothing_leaves_the_standard() {
        for text in [
            "[colors]\n",
            "[colors.dark]\n[colors.light]\n",
            "[overview]\n# commits = 12\n",
            "[refresh]\n[keys]\n",
        ] {
            assert_eq!(parse(text), Ok(Config::default()), "{text:?}");
        }
    }
}
