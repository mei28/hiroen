//! Measures what the contract sets a target for, on a repository given by path:
//! `just bench ~/dotfiles`. Times run from the key press to the last byte that completes the
//! screen, seen from the terminal's side.
//!
//! With a text after the path it times a search for it instead, and the page of the first file that
//! is found: `cargo bench --bench latency -- ~/dotfiles nvim`. Each letter has to change a number in
//! the headings, because that is how the end of a search shows on the screen.
//!
//! With the name of a function after that it times the page of the file instead, up to its functions,
//! and the page of this function: `cargo bench --bench latency -- ~/dotfiles float.lua toggle`.
//!
//! With an `H`, the start of a SHA and a path it times the pages that `H` opens from this file of this
//! commit and from the first line it changed, which has to be in a function:
//! `cargo bench --bench latency -- ~/dotfiles H c710ad5 float.lua`. With `disk` and not a SHA it does the
//! same for the first change that is not committed.

#[path = "../tests/pty/mod.rs"]
mod pty;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use nix::sys::resource::{UsageWho, getrusage};
use pty::{ROWS, Terminal, key};

const RUNS: usize = 20;
const IDLE: Duration = Duration::from_secs(31);

fn main() {
    let mut arguments = std::env::args()
        .skip(1)
        .filter(|argument| !argument.starts_with("--"));
    let directory = arguments
        .next()
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    println!("{} ({RUNS} runs, {ROWS} rows)", directory.display());
    let rest: Vec<String> = arguments.collect();
    match rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["H", commit, file] => return history(&directory, commit, file),
        [text, function] => return functions(&directory, text, function),
        [text] => return search(&directory, text),
        _ => panic!("what to time: {rest:?}"),
    }

    let mut open = Vec::new();
    let mut into_diff = Vec::new();
    let mut into_commit = Vec::new();
    let mut into_worktree = Vec::new();
    let mut back = Vec::new();
    for _ in 0..RUNS {
        let mut terminal = Terminal::open(&directory, &[]);
        let shown = terminal.wait_for("WORKTREES");
        open.push(shown - terminal.started);
        into_diff.push(time(&mut terminal, key::RIGHT, "@@"));
        back.push(time(&mut terminal, key::LEFT, "WORKTREES"));
        terminal.press(key::TAB);
        into_commit.push(time(&mut terminal, key::RIGHT, "FILES"));
        back.push(time(&mut terminal, key::LEFT, "WORKTREES"));
        into_worktree.push(open_last_worktree(&mut terminal));
        back.push(time(&mut terminal, key::LEFT, "WORKTREES"));
        terminal.press("q");
        terminal.wait_for_exit();
    }
    report("open", open);
    report("→ first change", into_diff);
    report("→ first commit", into_commit);
    report("→ last worktree", into_worktree);
    report("←", back);
    report("↓ held, last key to screen", hold(&directory));
    idle(&directory);
}

fn time(terminal: &mut Terminal, keys: &str, then: &str) -> Duration {
    let pressed = Instant::now();
    terminal.press(keys);
    terminal.wait_for(then) - pressed
}

/// From the key to the page with its rows. The page also has the headings of the overview, so
/// the end is where WORKTREES is gone and CHANGES is there: a page that still loads has neither.
fn open_last_worktree(terminal: &mut Terminal) -> Duration {
    terminal.press("G");
    terminal.settle(Duration::from_millis(50));
    let pressed = Instant::now();
    terminal.press(key::RIGHT);
    terminal.wait_until("the worktree", |screen| {
        screen.contains("› WORKTREE  ")
            && screen.contains("  CHANGES ")
            && !screen.contains("WORKTREES")
    }) - pressed
}

/// The first letter right after `/`, when git is still answering, and once more when it has answered.
/// Then the other letters, and the page of the first file.
fn search(directory: &Path, text: &str) {
    let mut at_once = Vec::new();
    let mut first = Vec::new();
    let mut others = Vec::new();
    let mut into_file = Vec::new();
    let mut back = Vec::new();
    let letters: Vec<String> = text.chars().map(String::from).collect();
    for _ in 0..RUNS {
        let mut terminal = Terminal::open(directory, &[]);
        terminal.wait_for("WORKTREES");
        terminal.settle(Duration::from_millis(100));
        terminal.press("/");
        at_once.push(time_letter(&mut terminal, &letters[0]));
        terminal.press(key::ESCAPE);
        terminal.wait_for("CHANGES");
        terminal.press("/");
        terminal.settle(Duration::from_millis(300));
        first.push(time_letter(&mut terminal, &letters[0]));
        for letter in &letters[1..] {
            others.push(time_letter(&mut terminal, letter));
        }
        let pressed = Instant::now();
        terminal.press(key::RIGHT);
        let is_open = |screen: &str| screen.contains(" › ") && screen.contains("  COMMITS ");
        into_file.push(terminal.wait_until("the page of a file", is_open) - pressed);
        back.push(time(&mut terminal, key::LEFT, "  FILES "));
        terminal.press("\x03");
        terminal.wait_for_exit();
    }
    report("/ and a letter at once", at_once);
    report("the first letter, later", first);
    if !others.is_empty() {
        report("each letter after it", others);
    }
    report("→ first file", into_file);
    report("← to the search", back);
}

/// The page of the first file that `text` finds, from the same key once to its commits and once to its
/// functions, and a key pressed between the two. Then the page of `function` and its newest commit.
fn functions(directory: &Path, text: &str, function: &str) {
    let mut to_commits = Vec::new();
    let mut to_functions = Vec::new();
    let mut meanwhile = Vec::new();
    let mut into_function = Vec::new();
    let mut into_diff = Vec::new();
    for _ in 0..RUNS {
        let mut terminal = Terminal::open(directory, &[]);
        terminal.wait_for("WORKTREES");
        terminal.press(&format!("/{text}"));
        terminal.wait_for("  FILES ");
        terminal.settle(Duration::from_millis(300));
        let pressed = Instant::now();
        terminal.press(key::RIGHT);
        let is_open = |screen: &str| screen.contains(" › ") && screen.contains("  COMMITS ");
        to_commits.push(terminal.wait_until("the commits of a file", is_open) - pressed);
        if !terminal.text().contains("  FUNCTIONS ") {
            let before = terminal.selected();
            let down = Instant::now();
            terminal.press(key::DOWN);
            let moved = terminal.wait_until("another selected row", |screen| {
                let selected = screen.lines().find(|line| line.contains('▎'));
                selected.is_some_and(|line| line.trim() != before)
            });
            if !terminal.text().contains("  FUNCTIONS ") {
                meanwhile.push(moved - down);
            }
        }
        to_functions.push(terminal.wait_for("  FUNCTIONS ") - pressed);

        terminal.press(&format!("/{function}"));
        terminal.wait_for(&format!("Search {function}█"));
        terminal.settle(Duration::from_millis(50));
        // The name can also be in the change of the file and in its commits, which come first.
        for _ in 0..2 {
            if !terminal.selected().contains("  line ") {
                terminal.press(key::TAB);
                terminal.settle(Duration::from_millis(50));
            }
        }
        let pressed = Instant::now();
        terminal.press(key::RIGHT);
        into_function.push(
            terminal.wait_until("the page of a function", |screen| {
                screen.contains(" › FUNCTION  ") && screen.contains("  COMMITS ")
            }) - pressed,
        );
        // The first row of the diff, which has an `@@`, can be above the screen.
        let pressed = Instant::now();
        terminal.press(key::RIGHT);
        let is_diff = |screen: &str| {
            let header = screen.lines().next().unwrap_or_default();
            !header.contains(" › FUNCTION  ") && (header.contains(" +") || header.contains(" −"))
        };
        into_diff.push(terminal.wait_until("the diff of a function", is_diff) - pressed);
        terminal.press("\x03");
        terminal.wait_for_exit();
    }
    report("→ file, its commits", to_commits);
    report("→ file, its functions", to_functions);
    if !meanwhile.is_empty() {
        report("↓ between the two", meanwhile);
    }
    report("→ function", into_function);
    report("→ its newest commit", into_diff);
}

/// What `H` opens, in a hiroen that has not looked for the functions of any file yet: the page of the
/// function around the first line that was removed and around the one that replaced it, from there the page
/// of its file, and the same page from the row of the file. Then a key pressed while hiroen looks.
fn history(directory: &Path, commit: &str, file: &str) {
    let mut from_removed = Vec::new();
    let mut from_added = Vec::new();
    let mut on_to_file = Vec::new();
    let mut into_file = Vec::new();
    let mut meanwhile = Vec::new();
    let is_function =
        |screen: &str| screen.contains(" › FUNCTION  ") && screen.contains("  COMMITS ");
    let is_file = |screen: &str| {
        let header = screen.lines().next().unwrap_or_default();
        header.contains(" › ")
            && !header.contains(" › COMMIT  ")
            && !header.contains(" › FUNCTION  ")
            && screen.contains("  COMMITS ")
    };
    let list = if commit == "disk" {
        "WORKTREES"
    } else {
        "  FILES "
    };
    for run in 0..RUNS {
        for (marker, times) in [(" - ", &mut from_removed), (" + ", &mut from_added)] {
            let mut terminal = open_first_change(directory, commit, file, marker);
            let pressed = Instant::now();
            terminal.press("H");
            times.push(terminal.wait_until("the page of a function", is_function) - pressed);
            if marker == " + " {
                let pressed = Instant::now();
                terminal.press("H");
                on_to_file.push(terminal.wait_until("the page of its file", is_file) - pressed);
                for shown in [" › FUNCTION  ", "@@", list] {
                    terminal.press(key::LEFT);
                    terminal.wait_for(shown);
                }
                let pressed = Instant::now();
                terminal.press("H");
                into_file.push(terminal.wait_until("the page of a file", is_file) - pressed);
            }
            terminal.press("q");
            terminal.wait_for_exit();
        }
        if run % 2 == 0 {
            let mut terminal = open_first_change(directory, commit, file, " - ");
            let before = terminal.selected();
            terminal.press("H");
            let pressed = Instant::now();
            terminal.press(key::DOWN);
            let has_moved = |screen: &str| {
                let selected = screen.lines().find(|line| line.contains('▎'));
                selected.is_some_and(|line| line.trim() != before)
            };
            meanwhile.push(terminal.wait_until("another selected row", has_moved) - pressed);
            terminal.press("q");
            terminal.wait_for_exit();
        }
    }
    report("H on a removed line", from_removed);
    report("H on an added line", from_added);
    report("H once more → its file", on_to_file);
    report("H on the row of the file", into_file);
    report("↓ right after H", meanwhile);
}

/// The diff of a file in a commit or of the first change on disk, with the first line selected that has this
/// marker. Three lines stand above the first one that changed.
fn open_first_change(directory: &Path, commit: &str, file: &str, marker: &str) -> Terminal {
    let mut terminal = Terminal::open(directory, &[]);
    terminal.wait_for("WORKTREES");
    if commit != "disk" {
        terminal.press(&format!("/{commit}"));
        terminal.wait_for("  COMMITS 1");
        terminal.press(key::RIGHT);
        terminal.wait_for("  FILES ");
        terminal.press(&format!("/{file}"));
        terminal.wait_for("  FILES 1");
        terminal.press(key::ESCAPE);
    }
    terminal.wait_until("the row of the file", |screen| {
        let selected = screen.lines().find(|line| line.contains('▎'));
        !screen.contains(&format!("Search {file}█"))
            && selected.is_some_and(|line| line.contains(file))
    });
    terminal.press(key::RIGHT);
    terminal.wait_for("@@");
    let downs = if marker == " - " { 3 } else { 4 };
    terminal.press(&key::DOWN.repeat(downs));
    terminal.wait_until("the changed line", |screen| {
        let selected = screen.lines().find(|line| line.contains('▎'));
        selected.is_some_and(|line| line.contains(marker))
    });
    // The colors of the diff and the refresh of the start would count as well.
    terminal.settle(Duration::from_millis(300));
    terminal
}

/// From the key to the rows it leaves. The letter itself can be on the screen before them.
fn time_letter(terminal: &mut Terminal, letter: &str) -> Duration {
    let headings = |screen: &str| -> Vec<String> {
        let lines = screen.lines().filter(|line| {
            let names = ["  FILES ", "  COMMITS ", "  BRANCHES ", "  WORKTREES "];
            names.iter().any(|name| line.starts_with(name))
        });
        lines.map(str::to_owned).collect()
    };
    let before = headings(&terminal.text());
    let pressed = Instant::now();
    terminal.press(letter);
    terminal.wait_until("other matches", |screen| {
        let now = headings(screen);
        !now.is_empty() && now != before && !screen.contains("  CHANGES ")
    }) - pressed
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let ms = |time: Duration| time.as_secs_f64() * 1e3;
    println!(
        "{name:<28} median {:6.1} ms   min {:6.1}   max {:6.1}   ({} times)",
        ms(times[times.len() / 2]),
        ms(times[0]),
        ms(times[times.len() - 1]),
        times.len(),
    );
}

/// Holds ↓ in the full history at 60 keys a second, twice the fastest macOS key repeat, and
/// measures how far the screen lags behind the last key.
fn hold(directory: &Path) -> Vec<Duration> {
    (0..5)
        .map(|_| {
            let mut terminal = Terminal::open(directory, &[]);
            terminal.wait_for("WORKTREES");
            terminal.press(key::TAB);
            terminal.press(&key::DOWN.repeat(8));
            terminal.press(key::RIGHT);
            terminal.wait_until("the history", |screen| !screen.contains("WORKTREES"));
            terminal.settle(Duration::from_millis(100));
            for _ in 0..90 {
                terminal.press(key::DOWN);
                // Takes what arrives as a terminal would, or the frames of the whole run would wait
                // and their processing here would count as lag.
                terminal.settle(Duration::from_millis(16));
            }
            // A marker no history shows: y names the commit it copied.
            let lag = time(&mut terminal, "y", "Copied");
            terminal.press("q");
            terminal.wait_for_exit();
            lag
        })
        .collect()
}

fn cpu_of_children() -> Duration {
    let usage = getrusage(UsageWho::RUSAGE_CHILDREN).expect("getrusage");
    let seconds = |time: nix::sys::time::TimeVal| {
        Duration::new(time.tv_sec() as u64, time.tv_usec() as u32 * 1000)
    };
    seconds(usage.user_time()) + seconds(usage.system_time())
}

/// The cpu time of an open but untouched hiroen, without what starting it costs.
fn idle(directory: &Path) {
    let run = |time: Duration| {
        let before = cpu_of_children();
        let mut terminal = Terminal::open(directory, &[]);
        terminal.wait_for("WORKTREES");
        terminal.settle(time);
        terminal.press("q");
        terminal.wait_for_exit();
        cpu_of_children() - before
    };
    let start = run(Duration::from_millis(300));
    let whole = run(IDLE);
    let extra = whole.saturating_sub(start);
    println!(
        "idle for {} s                {:.2}% of one core ({:.0} ms, starting took {:.0} ms)",
        IDLE.as_secs(),
        extra.as_secs_f64() / IDLE.as_secs_f64() * 100.0,
        extra.as_secs_f64() * 1e3,
        start.as_secs_f64() * 1e3,
    );
}
