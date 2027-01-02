//! The configuration file as its writer meets it: the real program, a real file and the README.

mod pty;
#[allow(dead_code)]
mod support;

use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use hiroen::{
    config::{self, Config},
    keys::Keys,
};
use pty::{Terminal, key};
use support::Fixture;
use tempfile::TempDir;
use vt100::Color;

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

const CONTROL_F: &str = "\x06";
const CONTROL_K: &str = "\x0b";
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
    terminal.wait_for("  Ctrl-P Ctrl-N select   → open   / search   ? keys   y copy   Esc close");
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press(key::RIGHT);
    terminal.wait_for(
        "  Ctrl-P Ctrl-N select   → open   Ctrl-B back   H history   ? keys   y copy   q close",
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

/// Copying and reading again tell that `?`, pressed before them, has done nothing.
#[test]
fn the_list_of_keys_has_the_keys_of_the_file_and_opens_with_its_own() {
    let settings = Settings::new(
        r#"
[keys]
down = ["ctrl+n", "down"]
first = []
help = ["ctrl+k"]
"#,
    );
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    terminal.wait_for("→ open   / search   Ctrl-K keys   y copy");
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press(CONTROL_N);
    terminal.press("?");
    terminal.press("y");
    terminal.wait_for("Copied b.txt");

    terminal.press(CONTROL_K);
    terminal.wait_for("› KEYS");
    let list = terminal.text();
    for row in [
        "    Ctrl-N ↓         down",
        "    no key           first",
        "    Ctrl-K           help",
        "  ← back   q close",
    ] {
        let mut lines = list.lines().map(str::trim_end);
        assert!(lines.any(|line| line == row), "{row}\n{list}");
    }
    terminal.press("?");
    terminal.press("r");
    terminal.wait_for("Refreshed");
    assert!(terminal.text().contains("› KEYS"), "{}", terminal.text());
    terminal.press(CONTROL_K);
    wait_for_selected(&mut terminal, "b.txt");
}

#[test]
fn without_a_key_the_list_of_keys_does_not_open() {
    let settings = Settings::new("[keys]\nhelp = []\n");
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    terminal.wait_for("→ open   / search   y copy");
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press("?");
    terminal.press("y");
    terminal.wait_for("Copied a.txt");
}

/// Copying tells that `/`, pressed before it, has opened nothing.
#[test]
fn the_search_opens_with_its_own_key_and_with_no_other() {
    let settings = Settings::new("[keys]\nsearch = ['ctrl+f', 'f']\n");
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    terminal.wait_for("→ open   Ctrl-F search   ? keys   y copy");
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press("/");
    terminal.press("y");
    terminal.wait_for("Copied a.txt");
    terminal.press(CONTROL_F);
    terminal.wait_for("Search █");
    // The second key is a letter, and letters are text now. The first one does nothing here.
    terminal.press("f");
    terminal.press(CONTROL_F);
    terminal.press("\x7fb.t");
    terminal.wait_for("Search b.t█");
    wait_for_selected(&mut terminal, "b.txt");
}

#[test]
fn without_a_key_the_search_does_not_open() {
    for (settings, footer, key, then) in [
        ("search = []", "→ open   ? keys", "/y", "Copied a.txt"),
        ("refresh = ['/']", "→ open   ? keys", "/", "Refreshed"),
        (
            "search = ['y']",
            "→ open   y search   ? keys   Esc",
            "y",
            "Search █",
        ),
    ] {
        let settings = Settings::new(format!("[keys]\n{settings}\n"));
        let repository = repository();
        let mut terminal = settings.open(&repository.root());
        terminal.wait_for(footer);
        wait_for_selected(&mut terminal, "a.txt");
        terminal.press(key);
        terminal.wait_for(then);
    }
}

/// Copying tells that `H`, pressed before it, has opened nothing. In a search the second key is a letter.
#[test]
fn the_history_opens_with_its_own_key_and_with_no_other() {
    let settings = Settings::new("[keys]\nhistory = ['ctrl+f', 'f']\n");
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press("H");
    terminal.press("y");
    terminal.wait_for("Copied a.txt");
    terminal.press("f");
    terminal.wait_for("This file has no commit yet");
    terminal.press(key::RIGHT);
    terminal.wait_for("← back   Ctrl-F history   ? keys");
    terminal.press(key::LEFT);
    terminal.press(key::LEFT);

    terminal.press("/f");
    terminal.wait_for("Search f█");
    terminal.press("\x7fb.t");
    wait_for_selected(&mut terminal, "b.txt");
    terminal.press(CONTROL_F);
    terminal.wait_for("This file has no commit yet");
    terminal.press(key::LEFT);
    terminal.wait_for("Search b.t█");
}

#[test]
fn without_a_key_the_history_does_not_open() {
    let settings = Settings::new("[keys]\nhistory = []\n");
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    wait_for_selected(&mut terminal, "a.txt");
    terminal.press("H");
    terminal.press("y");
    terminal.wait_for("Copied a.txt");
    terminal.press(key::RIGHT);
    terminal.wait_for("→ open   ← back   ? keys   y copy   q close");
}

/// `l` opens a row elsewhere. `Esc` has no action in this file and clears the search all the same.
#[test]
fn keys_that_are_no_text_do_what_the_file_says_while_a_person_types() {
    let settings = Settings::new(
        r#"
[keys]
open = ["l", "ctrl+f"]
back_or_close = ["ctrl+k"]
"#,
    );
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    terminal.wait_for("l open");
    wait_for_selected(&mut terminal, "a.txt");
    for clear in [key::ESCAPE, CONTROL_K] {
        terminal.press("/l");
        terminal
            .wait_for("type to narrow   ↑↓ select   Ctrl-F open   Tab next section   Esc clear");
        terminal.wait_for("Search l█");
        terminal.press("\x7fc.txt");
        wait_for_selected(&mut terminal, "c.txt");
        terminal.press(CONTROL_F);
        terminal.wait_for("This file has no commit yet");
        terminal.press(key::LEFT);
        terminal.wait_for("Search c.txt█");
        terminal.press(clear);
        terminal.wait_for("CHANGES 3");
    }
}

/// A color for both backgrounds, an RGB color, and one color for each.
const COLORS: &str = r##"
[colors]
heading = "#d9a93c"
selection_background = 24
error = "bright_red"

[colors.dark]
added = 114

[colors.light]
added = 22
"##;

#[test]
fn colors_of_the_file_are_on_the_screen() {
    let settings = Settings::new(COLORS);
    let repository = repository();
    let mut terminal = settings.open(&repository.root());
    wait_for_selected(&mut terminal, "a.txt");
    let heading = terminal.cell("CHANGES");
    assert_eq!(heading.fgcolor(), Color::Rgb(0xd9, 0xa9, 0x3c));
    assert!(heading.bold(), "only the color changes");
    let added = terminal.cell("+1");
    assert_eq!(added.fgcolor(), Color::Idx(114), "the background is dark");
    assert_eq!(added.bgcolor(), Color::Idx(24), "the row is selected");
    assert_eq!(
        terminal.cell("[main]").fgcolor(),
        Color::Idx(8),
        "not in the file"
    );
}

/// Dark text on a light background, and nothing about the 16 colors.
const LIGHT: &str = "\x1b]10;rgb:1a1a/1a1a/1a1a\x1b\\\x1b]11;rgb:fafa/fafa/f5f5\x1b\\\x1b[?62;22c";

#[test]
fn colors_for_one_background_come_with_the_answer_of_the_terminal() {
    let settings = Settings::new(COLORS);
    let repository = repository();
    for (is_light, color) in [(false, 114), (true, 22)] {
        let mut terminal = Terminal::open_silent(&repository.root(), &settings.environment());
        wait_for_selected(&mut terminal, "a.txt");
        let before = terminal.cell("+1");
        assert_eq!(before.fgcolor(), Color::Idx(2), "nothing is known yet");
        assert_eq!(before.bgcolor(), Color::Idx(24), "this one is for both");
        if is_light {
            terminal.press(LIGHT);
        } else {
            terminal.report_colors();
        }
        terminal.wait_for_color("+1", Color::Idx(color));
    }
}

/// The question for the background, which comes after those for the other colors.
const QUESTION: &str = "\x1b]11;?";

/// Such a terminal shows 256 colors and no RGB.
#[test]
fn without_rgb_the_terminal_is_asked_for_its_colors_only_when_the_file_depends_on_them() {
    let repository = repository();
    for (content, is_asked, color) in [
        ("", false, 2),
        ("[colors]\nadded = 28\n", false, 28),
        ("[colors.light]\n", false, 2),
        ("[colors.light]\nadded = 22\n", true, 2),
        ("[colors.dark]\nadded = 114\n", true, 114),
        ("[colors.dark]\nadded = '#87d787'\n", true, 2),
    ] {
        let settings = Settings::new(content);
        let mut environment = settings.environment().to_vec();
        environment.push(("COLORTERM", OsStr::new("")));
        let mut terminal = Terminal::open(&repository.root(), &environment);
        wait_for_selected(&mut terminal, "a.txt");
        let written = String::from_utf8_lossy(&terminal.written);
        assert_eq!(written.contains(QUESTION), is_asked, "{content}");
        terminal.wait_for_color("+1", Color::Idx(color));
        let selected = terminal.cell("a.txt");
        assert!(selected.inverse(), "no background is mixed: {content}");
    }
}

/// Reverse video and bold are no colors, so they stay, with and without colors in the file.
#[test]
fn no_color_leaves_out_every_color_and_nothing_else() {
    let repository = repository();
    for content in [COLORS, ""] {
        let settings = Settings::new(content);
        let mut environment = settings.environment().to_vec();
        environment.push(("NO_COLOR", OsStr::new("1")));
        let mut terminal = Terminal::open(&repository.root(), &environment);
        wait_for_selected(&mut terminal, "a.txt");
        let written = String::from_utf8_lossy(&terminal.written);
        assert!(!written.contains(QUESTION), "no color depends on it");
        assert!(terminal.cell("CHANGES").bold(), "a heading");
        for (text, is_selected) in [("a.txt", true), ("+1", true), ("b.txt", false)] {
            let cell = terminal.cell(text);
            assert_eq!(cell.inverse(), is_selected, "{text} with {content:?}");
            assert_eq!(cell.fgcolor(), Color::Default, "{text}");
            assert_eq!(cell.bgcolor(), Color::Default, "{text}");
        }
        // The new file has one added line, which is selected.
        terminal.press(key::RIGHT);
        terminal.wait_for("one line");
        assert!(terminal.cell("one line").inverse(), "a line of a diff");
    }
}

#[test]
fn the_first_screen_lists_as_many_commits_as_the_file_says() {
    let repository = Fixture::new();
    for number in 10..=19 {
        repository.commit(&format!("feat: step {number}"));
    }
    for (commits, first, missing) in [(3, "step 17", "step 16"), (9, "step 11", "step 10")] {
        let settings = Settings::new(format!("[overview]\ncommits = {commits}\n"));
        let mut terminal = settings.open(&repository.root());
        terminal.wait_for("all 10 commits");
        let page = terminal.text();
        assert!(page.contains("step 19") && page.contains(first), "{page}");
        // The branch below shows the subject of the newest commit only.
        assert!(!page.contains(missing), "{page}");
    }
}

#[test]
fn the_page_of_a_file_with_functions_lists_as_many_commits_as_the_file_says() {
    let repository = Fixture::new();
    for number in 10..=19 {
        let source = format!("fn step() {{\n    go({number});\n}}\n");
        repository.write("steps.rs", source);
        repository.commit(&format!("feat: step {number}"));
    }
    let settings = Settings::new("[overview]\ncommits = 3\n");
    let mut terminal = settings.open(&repository.root());
    terminal.wait_for("WORKTREES");
    terminal.press("/steps.rs");
    terminal.wait_for("FILES 1");
    terminal.press(key::RIGHT);
    terminal.wait_for("FUNCTIONS 1");
    let page = terminal.text();
    assert!(page.contains("all 10 commits ›"), "{page}");
    assert!(page.contains("step 17"), "{page}");
    assert!(!page.contains("step 16"), "{page}");
}

/// A second hiroen has the standard interval and tells when that is over. How long it takes
/// depends on the machine, because hiroen waits longer after a refresh that cost more.
#[test]
fn a_long_interval_delays_the_next_refresh() {
    let repository = repository();
    let open = |content| {
        // The folder is gone after this block, and hiroen has read the file by then.
        let settings = Settings::new(content);
        let mut terminal = settings.open(&repository.root());
        wait_for_selected(&mut terminal, "a.txt");
        // The first refresh of a program that was just built costs more than all others.
        terminal.press("r");
        terminal.wait_for("Refreshed");
        terminal
    };
    let mut rare = open("[refresh]\ninterval = 3600\n");
    let mut standard = open("");
    repository.write("later.txt", "one line\n");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !standard.text().contains("later.txt") {
        assert!(Instant::now() < deadline, "no refresh after a minute");
        standard.settle(Duration::from_millis(100));
    }
    rare.settle(Duration::from_secs(3));
    assert!(!rare.text().contains("later.txt"), "{}", rare.text());
    rare.press("r");
    rare.wait_for("later.txt");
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
        r#"hiroen has no section "key", only keys, colors, overview, refresh"#,
    ),
    (
        b"[keys]\ndown = []\nopne = [\"o\"]\n",
        3,
        "hiroen has no action \"opne\", only up, down, page_up, page_down, first, last, next_section, \
         previous_section, open, history, back, back_or_close, close, copy, refresh, search, help",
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
    (
        b"[colors]\nadded = 2\nadd = 2\n",
        3,
        "hiroen has no color for \"add\", only for dim, heading, hunk, frame, selection_bar, line_number, \
         added, removed, modified, renamed, staged, merge_commit, current, local_branch, remote_branch, \
         tag, error, syntax_comment, syntax_string, syntax_type, syntax_function, syntax_keyword, \
         syntax_constant, selection_background, added_background, removed_background, \
         added_words_background, removed_words_background, and the sections dark and light",
    ),
    (
        b"[colors.dark]\nlight = 2\n",
        2,
        "hiroen has no color for \"light\", only for dim, heading, hunk, frame, selection_bar, line_number, \
         added, removed, modified, renamed, staged, merge_commit, current, local_branch, remote_branch, \
         tag, error, syntax_comment, syntax_string, syntax_type, syntax_function, syntax_keyword, \
         syntax_constant, selection_background, added_background, removed_background, \
         added_words_background, removed_words_background",
    ),
    (
        b"[colors]\nadded = \"red\"\nremoved = \"grean\"\n",
        3,
        "hiroen does not know the color \"grean\". It knows black, red, green, yellow, blue, magenta, cyan, \
         white, each also after bright_, the numbers 0 to 255 without quotes, and \"#rrggbb\" with six \
         hexadecimal digits",
    ),
    (
        b"[colors]\nadded = 255\nremoved = 256\n",
        3,
        "hiroen does not know the color 256. It knows black, red, green, yellow, blue, magenta, cyan, \
         white, each also after bright_, the numbers 0 to 255 without quotes, and \"#rrggbb\" with six \
         hexadecimal digits",
    ),
    (
        b"[colors.light]\nadded = -1\n",
        2,
        "hiroen does not know the color -1. It knows black, red, green, yellow, blue, magenta, cyan, \
         white, each also after bright_, the numbers 0 to 255 without quotes, and \"#rrggbb\" with six \
         hexadecimal digits",
    ),
    (
        b"[colors]\nadded = 0x1ff\n",
        2,
        "hiroen does not know the color 0x1ff. It knows black, red, green, yellow, blue, magenta, cyan, \
         white, each also after bright_, the numbers 0 to 255 without quotes, and \"#rrggbb\" with six \
         hexadecimal digits",
    ),
    (
        b"[colors]\nadded = 99999999999999999999\n",
        2,
        "hiroen does not know the color 99999999999999999999. It knows black, red, green, yellow, blue, magenta, cyan, \
         white, each also after bright_, the numbers 0 to 255 without quotes, and \"#rrggbb\" with six \
         hexadecimal digits",
    ),
    (
        b"[colors]\ntag = \"#33333\"\n",
        2,
        "hiroen does not know the color \"#33333\". It knows black, red, green, yellow, blue, magenta, cyan, \
         white, each also after bright_, the numbers 0 to 255 without quotes, and \"#rrggbb\" with six \
         hexadecimal digits",
    ),
    (
        b"[colors]\ntag = \"28\"\n",
        2,
        "hiroen does not know the color \"28\". It knows black, red, green, yellow, blue, magenta, cyan, \
         white, each also after bright_, the numbers 0 to 255 without quotes, and \"#rrggbb\" with six \
         hexadecimal digits",
    ),
    (
        b"[colors]\nadded = [\"red\"]\n",
        2,
        r##"a color has to be a name, a number or six digits, such as "green", 28 or "#8dba74""##,
    ),
    (
        b"colors = \"red\"\n",
        1,
        "colors has to be a section, write [colors] and the colors below it",
    ),
    (
        b"[colors]\nadded = 2\ndark = \"#333333\"\n",
        3,
        "colors.dark has to be a section, write [colors.dark] and the colors below it",
    ),
    (
        b"[[overview]]\ncommits = 12\n",
        1,
        "overview has to be a section, write [overview] and the settings below it",
    ),
    (
        b"\nrefresh = 10\n",
        2,
        "refresh has to be a section, write [refresh] and the settings below it",
    ),
    (
        b"[overview]\ncommits = 12\ncommit = 12\n",
        3,
        r#"hiroen has no setting "commit" in overview, only commits"#,
    ),
    (
        b"[refresh]\nevery = 10\n",
        2,
        r#"hiroen has no setting "every" in refresh, only interval"#,
    ),
    (
        b"[overview]\ncommits = \"12\"\n",
        2,
        "commits has to be a whole number from 1 to 100, without quotes",
    ),
    (
        b"[overview]\ncommits = 1.5\n",
        2,
        "commits has to be a whole number from 1 to 100, without quotes",
    ),
    (
        b"[overview]\ncommits = 0\n",
        2,
        "commits has to be a whole number from 1 to 100, without quotes",
    ),
    (
        b"[overview]\ncommits = 101\n",
        2,
        "commits has to be a whole number from 1 to 100, without quotes",
    ),
    (
        b"[overview]\ncommits = -1\n",
        2,
        "commits has to be a whole number from 1 to 100, without quotes",
    ),
    (
        b"[overview]\ncommits = 99999999999999999999\n",
        2,
        "commits has to be a whole number from 1 to 100, without quotes",
    ),
    (
        b"[keys]\n[refresh]\ninterval = 0\n",
        3,
        "interval has to be a whole number of seconds from 1 to 3600, without quotes",
    ),
    (
        b"[keys]\n[refresh]\ninterval = 3601\n",
        3,
        "interval has to be a whole number of seconds from 1 to 3600, without quotes",
    ),
    (
        b"[keys]\n[refresh]\ninterval = 0.5\n",
        3,
        "interval has to be a whole number of seconds from 1 to 3600, without quotes",
    ),
    (
        b"[keys]\n[refresh]\ninterval = \"10\"\n",
        3,
        "interval has to be a whole number of seconds from 1 to 3600, without quotes",
    ),
    (
        b"[colors]\nadded = ff0000\n",
        2,
        r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##,
    ),
    (
        b"[colors]\nadded = 1e3a5f\n",
        2,
        r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##,
    ),
    (
        b"[colors]\nadded = #ff0000\n",
        2,
        r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##,
    ),
    (
        b"[colors]\nadded = green\n",
        2,
        r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##,
    ),
    (
        b"[refresh]\n\ninterval = 5s",
        3,
        r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##,
    ),
    (
        b"[refresh]\ninterval = ten\n",
        2,
        r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##,
    ),
    (
        b"[overview]\ncommits =\n",
        2,
        r##"this value is neither a text in quotes, such as "#d9a93c", nor a number, such as 12"##,
    ),
    // The first one in the file, although hiroen looks at all colors together.
    (
        b"[colors]\ndark.added = 2\ntag = [2]\ndark.removed = 301\n",
        3,
        r##"a color has to be a name, a number or six digits, such as "green", 28 or "#8dba74""##,
    ),
    (
        b"[colors]\nadded = 2\n[keys]\ndown = 1\n[colors.dark]\nadded = 256\n",
        4,
        r#"down has to be a list of keys, such as ["a", "ctrl+b"]"#,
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

const ACTIONS: [&str; 17] = [
    "up",
    "down",
    "page_up",
    "page_down",
    "first",
    "last",
    "next_section",
    "previous_section",
    "open",
    "history",
    "back",
    "back_or_close",
    "close",
    "copy",
    "refresh",
    "search",
    "help",
];

const TEXTS: [&str; 23] = [
    "dim",
    "heading",
    "hunk",
    "frame",
    "selection_bar",
    "line_number",
    "added",
    "removed",
    "modified",
    "renamed",
    "staged",
    "merge_commit",
    "current",
    "local_branch",
    "remote_branch",
    "tag",
    "error",
    "syntax_comment",
    "syntax_string",
    "syntax_type",
    "syntax_function",
    "syntax_keyword",
    "syntax_constant",
];

const BACKGROUNDS: [&str; 5] = [
    "selection_background",
    "added_background",
    "removed_background",
    "added_words_background",
    "removed_words_background",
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

/// A row can be about several actions, and then it has all keys of each.
#[test]
fn the_table_of_keys_in_the_readme_has_the_standard_keys_and_no_others() {
    let readme = include_str!("../README.md");
    let (_, section) = readme.split_once("\n## Keys\n").expect("the section");
    let lines = section.lines().skip_while(|line| !line.starts_with("|---"));
    let lines = lines.skip(1).take_while(|line| line.starts_with('|'));
    let rows: Vec<Vec<&str>> = lines
        .map(|line| {
            let keys = line.split('|').nth(1).expect("the first column");
            keys.split('`').skip(1).step_by(2).collect()
        })
        .collect();

    let groups = Keys::default().groups();
    let mut standard = vec![];
    for (keys, action) in groups.iter().flat_map(|group| &group.actions) {
        let keys: Vec<&str> = keys.split(' ').collect();
        let has_all = |row: &Vec<&str>| keys.iter().all(|key| row.contains(key));
        assert!(rows.iter().any(has_all), "{keys:?} of {action}");
        standard.extend(keys);
    }
    let mut table = rows.concat();
    table.sort_unstable();
    standard.sort_unstable();
    assert_eq!(table, standard);
}

/// That their values are the standard ones is what the test above says about the same block.
#[test]
fn the_readme_shows_the_standard_of_every_color_and_number() {
    let mut examples = examples().into_iter();
    let block = examples.find(|block| block.contains("\npage_up = ["));
    let block = block.expect("a block with all actions");
    let sets = |name: &str| {
        let start = format!("{name} = ");
        block.lines().any(|line| line.starts_with(&start))
    };
    for name in TEXTS.iter().chain(&["commits", "interval"]) {
        assert!(sets(name), "{name}");
    }
    // They have no fixed standard, so the block has them as comments with an example.
    for name in BACKGROUNDS {
        assert!(!sets(name), "{name}");
        assert!(sets(&format!("# {name}")), "{name}");
    }
    let whole = block.replace("\n# [", "\n[");
    let whole = BACKGROUNDS.iter().fold(whole, |whole, name| {
        whole.replace(&format!("\n# {name} = "), &format!("\n{name} = "))
    });
    let settings = Settings::new(whole);
    let config = config::read(&settings.path()).expect("the comments are settings too");
    assert_ne!(config, Config::default());
}

#[test]
fn every_example_in_the_readme_is_without_a_mistake() {
    for block in examples() {
        let settings = Settings::new(block);
        assert!(config::read(&settings.path()).is_ok(), "{block}");
    }
}
