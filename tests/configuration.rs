//! The configuration file as its writer meets it: the real program, a real file and the README.

mod pty;
#[allow(dead_code)]
mod support;

use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use hiroen::config::{self, Config};
use pty::{Terminal, key};
use support::Fixture;
use tempfile::TempDir;

/// A folder for `XDG_CONFIG_HOME`.
struct Settings(TempDir);

impl Settings {
    fn new(content: impl AsRef<[u8]>) -> Self {
        let settings = Self(TempDir::new().unwrap());
        fs::create_dir(settings.0.path().join("hiroen")).unwrap();
        fs::write(settings.path(), content).unwrap();
        settings
    }

    fn path(&self) -> PathBuf {
        self.0.path().join("hiroen/config.toml")
    }

    /// Starts hiroen in `directory` with this configuration and nothing else of the user's.
    fn open(&self, directory: &Path) -> Terminal {
        Terminal::open(directory, &self.environment())
    }

    fn environment(&self) -> [(&str, &OsStr); 3] {
        [
            ("XDG_CONFIG_HOME", self.0.path().as_os_str()),
            ("GIT_CONFIG_GLOBAL", OsStr::new("/dev/null")),
            ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
        ]
    }
}

/// Three new files, of which the first is selected.
fn repository() -> Fixture {
    let fixture = Fixture::new();
    fixture.commit("feat: begin");
    for name in ["a.txt", "b.txt", "c.txt"] {
        fixture.write(name, "one line\n");
    }
    fixture
}

fn wait_for_selected(terminal: &mut Terminal, row: &str) {
    terminal.wait_until(row, |page| {
        let selected = page.lines().find(|line| line.contains('▎'));
        selected.is_some_and(|line| line.contains(row))
    });
}

const CONTROL_N: &str = "\x0e";
const CONTROL_P: &str = "\x10";
const CONTROL_C: &str = "\x03";

#[test]
fn keys_that_the_file_adds_move_the_selection() {
    let settings = Settings::new(
        r#"
[keys]
down = ["down", "j", "ctrl+n"]
up = ["up", "k", "ctrl+p"]
"#,
    );
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press(CONTROL_N);
    wait_for_selected(&mut terminal, "b.txt");
    terminal.press(CONTROL_P);
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press("j");
    terminal.press(key::DOWN);
    wait_for_selected(&mut terminal, "c.txt");
    assert!(
        terminal.text().contains("↑↓ select   → open"),
        "the first keys are the same:\n{}",
        terminal.text()
    );
}

/// Where the file is for most people. An empty `XDG_CONFIG_HOME` counts as none.
#[test]
fn the_file_in_the_home_folder_is_read() {
    let home = TempDir::new().unwrap();
    let folder = home.path().join(".config/hiroen");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("config.toml"), "[keys]\nclose = ['x']\n").unwrap();
    let environment = [
        ("HOME", home.path().as_os_str()),
        ("XDG_CONFIG_HOME", OsStr::new("")),
        ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
    ];
    let repository = repository();
    let mut terminal = Terminal::open(&repository.root(), &environment);
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press("x");
    assert!(terminal.wait_for_exit().success());
}

#[test]
fn the_footer_shows_the_first_keys_of_the_file() {
    let settings = Settings::new(
        r#"
[keys]
down = ["ctrl+n", "down"]
up = ["ctrl+p", "up"]
back = ["ctrl+b"]
"#,
    );
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    terminal.wait_for("  Ctrl-P Ctrl-N select   → open   Tab next section   y copy   Esc close");
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press(key::RIGHT);
    terminal.wait_for(
        "  Ctrl-P Ctrl-N select   → open   Ctrl-B back   Tab next section   y copy   q close",
    );
}

/// What `y` copies tells which row is selected once all keys before it are done.
#[test]
fn a_key_that_the_file_takes_away_does_nothing() {
    let settings = Settings::new("[keys]\ndown = ['ctrl+n']\nlast = []\n");
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    wait_for_selected(&mut terminal, "a.txt");
    for freed in ["j", key::DOWN, "G"] {
        terminal.press(freed);
    }
    terminal.press(CONTROL_N);
    terminal.press("y");
    terminal.wait_for("Copied b.txt");
}

#[test]
fn control_c_closes_hiroen_when_no_other_key_does() {
    let settings = Settings::new("[keys]\nclose = []\nback_or_close = []\n");
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    terminal.wait_for("y copy   Ctrl-C close");
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press("q");
    terminal.press("j");
    wait_for_selected(&mut terminal, "b.txt");
    terminal.press(CONTROL_C);
    assert!(terminal.wait_for_exit().success());
}

/// Files with a mistake, its line and what hiroen says about it.
const MISTAKES: &[(&[u8], usize, &str)] = &[
    // The parser of TOML finds these, and its words are used.
    (
        b"[keys]\ndown = [down]\n",
        2,
        "string values must be quoted, expected literal string",
    ),
    (
        b"[keys]\ndown = \"\"\"j\n",
        2,
        "invalid multi-line basic string, expected `\"`",
    ),
    (
        b"[keys]\nup = []\nup = []\ndown = [,]\n",
        3,
        "duplicate key",
    ),
    (
        b"[keys]\ndown = [\"n]\n",
        2,
        "invalid basic string, expected `\"`",
    ),
    (b"[keys]\n# caf\xe9\ndown = []\n", 2, "this is not UTF-8"),
    (
        b"[keys]\n\n[key]\n",
        3,
        r#"hiroen has no section "key", only keys"#,
    ),
    (
        b"[keys]\ndown = []\nopne = [\"o\"]\n",
        3,
        "hiroen has no action \"opne\", only up, down, page_up, page_down, first, last, next_section, \
         previous_section, open, back, back_or_close, close, copy, refresh",
    ),
    (
        b"keys = [\"j\"]\n",
        1,
        "keys has to be a section, write [keys] and the actions below it",
    ),
    (
        b"[keys]\ndown = \"j\"\n",
        2,
        r#"down has to be a list of keys, such as ["a", "ctrl+b"]"#,
    ),
    (
        b"[keys]\ndown = [\n  \"j\",\n  1,\n]\n",
        4,
        r#"a key has to be a text in quotes, such as "a""#,
    ),
    (
        b"[keys]\ndown = [[\"n\"]]\n",
        2,
        r#"a key has to be a text in quotes, such as "a""#,
    ),
    (
        b"[keys]\nup = [\"\xe2\x86\x91\"]\n",
        2,
        r#"the name of "↑" in this file is "up""#,
    ),
    (
        b"[keys]\ndown = [\"shift+?\"]\n",
        2,
        r#"a terminal sends the character that shift types, write that instead of "shift+?""#,
    ),
    (
        b"[keys]\ndown = [\"end\"]\n",
        2,
        "hiroen does not know the key \"end\". It knows any character and up, down, left, right, enter, \
         esc, tab, space, backspace, pageup, pagedown, each also after ctrl+, alt+ or shift+",
    ),
    (
        b"[keys]\ndown = [\"down\", \"ctrl+j\"]\n",
        2,
        r#""ctrl+j" and "enter" are the same key in a terminal, write "enter""#,
    ),
    (
        b"[keys]\ndown = [\"alt+[\"]\n",
        2,
        r#"a terminal does not send "alt+[" as a key that hiroen can read, choose another one"#,
    ),
    (
        b"[keys]\nclose = [\"q\", \"ctrl+c\"]\n",
        2,
        "ctrl+c always closes hiroen and cannot be set, leave it out",
    ),
    (
        b"[keys]\ndown = [\"n\",\n  \"n\"]\n",
        3,
        r#""n" is already a key of down"#,
    ),
    (
        b"[keys]\nup = [\"n\"]\ndown = [\"n\"]\n",
        3,
        r#""n" is already a key of up"#,
    ),
    (
        b"[keys]\nup = [\"down\", 1]\nback = [2]\n\n[a]\n",
        2,
        r#"a key has to be a text in quotes, such as "a""#,
    ),
    (
        b"[keys]\nup = [\"ctrl+alt+n\"]\ndown = [\"alt+ctrl+n\"]\n",
        3,
        r#""alt+ctrl+n" is already a key of up"#,
    ),
];

#[test]
fn every_mistake_is_told_with_its_line() {
    for (content, line, reason) in MISTAKES {
        let settings = Settings::new(content);
        let path = settings.path();
        let error = config::read(&path).unwrap_err().to_string();
        assert_eq!(error, format!("{}:{line}: {reason}", path.display()));
    }
}

/// The folder is no repository, and git would say so if hiroen had asked it.
#[test]
fn every_mistake_ends_hiroen_before_it_touches_the_screen() {
    for (content, line, reason) in MISTAKES {
        let settings = Settings::new(content);
        let message = format!("{}:{line}: {reason}", settings.path().display());
        ends_with_only(&settings, &message);
    }
}

#[test]
fn a_file_that_cannot_be_read_ends_hiroen_in_the_same_way() {
    let settings = Settings::new("");
    let path = settings.path();
    fs::remove_file(&path).unwrap();
    symlink("gone.toml", &path).unwrap();
    let message = format!("{}: this link leads to nothing", path.display());
    ends_with_only(&settings, &message);

    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let message = format!("{}: Is a directory (os error 21)", path.display());
    ends_with_only(&settings, &message);
}

/// All that hiroen writes is the message, so no sequence for the terminal either.
fn ends_with_only(settings: &Settings, message: &str) {
    let elsewhere = TempDir::new().unwrap();
    let mut terminal = Terminal::open_in_a_shell(elsewhere.path(), &settings.environment());
    terminal.wait_for("ended with ");
    let written = String::from_utf8_lossy(&terminal.written);
    assert_eq!(written, format!("hiroen: {message}\r\nended with 1"));
    terminal.press("\n");
    terminal.wait_for_exit();
}

const ACTIONS: [&str; 14] = [
    "up",
    "down",
    "page_up",
    "page_down",
    "first",
    "last",
    "next_section",
    "previous_section",
    "open",
    "back",
    "back_or_close",
    "close",
    "copy",
    "refresh",
];

/// The blocks of TOML in the README.
fn examples() -> Vec<&'static str> {
    let readme = include_str!("../README.md");
    let blocks = readme.split("```toml\n").skip(1);
    blocks
        .map(|rest| rest.split_once("```").expect("the end of the block").0)
        .collect()
}

#[test]
fn the_readme_shows_the_standard_keys_of_every_action() {
    let names = |block: &str, action: &str| {
        let start = format!("{action} = [");
        block.lines().any(|line| line.starts_with(&start))
    };
    let examples = examples();
    let mut whole = examples
        .iter()
        .filter(|block| ACTIONS.iter().all(|action| names(block, action)));
    let block = whole.next().expect("a block with all actions");
    let standard = config::read(&Settings::new(block).path());
    assert_eq!(standard, Ok(Config::default()));
}

#[test]
fn every_example_in_the_readme_is_without_a_mistake() {
    for block in examples() {
        let settings = Settings::new(block);
        assert!(config::read(&settings.path()).is_ok(), "{block}");
    }
}
