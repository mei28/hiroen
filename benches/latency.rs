//! Measures what the contract sets a target for, on a repository given by path:
//! `just bench ~/dotfiles`. Times run from the key press to the last byte that completes the
//! screen, seen from the terminal's side.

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
    let directory = std::env::args()
        .skip(1)
        .find(|argument| !argument.starts_with("--"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    println!("{} ({RUNS} runs, {ROWS} rows)", directory.display());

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

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let ms = |time: Duration| time.as_secs_f64() * 1e3;
    println!(
        "{name:<28} median {:6.1} ms   min {:6.1}   max {:6.1}",
        ms(times[times.len() / 2]),
        ms(times[0]),
        ms(times[times.len() - 1]),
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
