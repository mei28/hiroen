//! hiroen as a user meets it: the real program in a terminal, on a real repository.

mod pty;

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use pty::{Terminal, key};
use tempfile::TempDir;

/// A repository with something under every heading, and a `git` that writes down how it is started.
struct Fixture {
    _directory: TempDir,
    repository: PathBuf,
    shims: PathBuf,
    log: PathBuf,
    remote: TcpListener,
}

impl Fixture {
    fn new() -> Self {
        let directory = TempDir::new().expect("a temporary directory");
        let root = directory.path().canonicalize().expect("its real path");
        let repository = root.join("旅館");
        let shims = root.join("bin");
        let log = root.join("git.log");
        fs::create_dir_all(&repository).expect("mkdir");
        fs::create_dir_all(&shims).expect("mkdir");
        fs::write(&log, "").expect("the log");
        let real = which_git();
        let shim = shims.join("git");
        fs::write(
            &shim,
            format!(
                // One write for a line, because hiroen starts several at the same time.
                "#!/bin/sh\nline=$(printf '%s\\037' \"$@\")\nprintf '%s\\n' \"$line\" >> '{log}'\nexec '{real}' \"$@\"\n",
                log = log.display(),
                real = real.display(),
            ),
        )
        .expect("the shim");
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).expect("chmod");

        let remote = TcpListener::bind("127.0.0.1:0").expect("a port");
        remote.set_nonblocking(true).expect("nonblocking");
        let fixture = Self {
            _directory: directory,
            repository,
            shims,
            log,
            remote,
        };
        fixture.fill();
        fixture
    }

    fn fill(&self) {
        self.git(&["init", "--quiet", "--initial-branch=main"]);
        for number in 1..=60 {
            self.write("src/lib.rs", &source(number));
            self.commit(&format!("feat: step {number}"));
        }
        self.write("縁側/障子.txt", "一\n二\n三\n");
        self.commit("feat: 広縁に椅子を二つ置く");
        self.git(&["branch", "merged-work"]);
        self.git(&["switch", "--quiet", "--create", "side-work"]);
        self.write("side.md", "# side\n");
        self.commit("docs: only on the side branch");
        self.git(&["switch", "--quiet", "main"]);
        self.fill_the_other_tree();
        // On the server's side, for a program that would ask it.
        let port = self.remote.local_addr().expect("the port").port();
        self.git(&[
            "remote",
            "add",
            "origin",
            &format!("http://127.0.0.1:{port}/x.git"),
        ]);
        self.git(&["config", "core.untrackedCache", "true"]);

        self.write("src/lib.rs", &source(61));
        self.write("縁側/障子.txt", "一\n二と半分\n三\n");
        self.write("staged.txt", "staged\n");
        self.git(&["add", "staged.txt"]);
        self.write("新しい部屋.txt", "ひとつ\nふたつ\n");
        set_a_new_time(&self.repository.join("same.txt"));
    }

    /// One commit that the base does not have, and a change of each kind on top of it. The commit
    /// and the work tree both change `src/lib.rs`, at its two ends.
    fn fill_the_other_tree(&self) {
        let tree = self.other_tree();
        let path = tree.to_str().expect("UTF-8");
        self.git(&["worktree", "add", "--quiet", "-b", "tree-work", path]);
        let committed = format!("// in the commit\n// also in it\n{}", source(60));
        write(&tree.join("src/lib.rs"), &committed);
        git_in(
            &tree,
            &[
                "commit",
                "--quiet",
                "--all",
                "--message",
                "feat: work beside main",
            ],
        );
        write(
            &tree.join("src/lib.rs"),
            &format!("{committed}// only on disk\n"),
        );
        write(&tree.join("zabuton.txt"), "two cushions\n");
        git_in(&tree, &["add", "zabuton.txt"]);
        write(&tree.join("窓.txt"), "庭が見える\n");
        set_a_new_time(&tree.join("same.txt"));
    }

    fn other_tree(&self) -> PathBuf {
        self.repository.with_file_name("other-tree")
    }

    fn write(&self, path: &str, content: &str) {
        write(&self.repository.join(path), content);
    }

    fn commit(&self, subject: &str) {
        self.write("same.txt", "same\n");
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", subject]);
    }

    fn git(&self, arguments: &[&str]) {
        git_in(&self.repository, arguments);
    }

    fn open(&self) -> Terminal {
        let mut path = OsString::from(&self.shims);
        path.push(":");
        path.push(std::env::var_os("PATH").expect("PATH"));
        let mut environment: Vec<(&str, &OsStr)> = vec![("PATH", &path)];
        let isolation = isolation();
        environment.extend(
            isolation
                .iter()
                .map(|(name, value)| (*name, value.as_os_str())),
        );
        let mut terminal = Terminal::open(&self.repository, &environment);
        terminal.wait_for("WORKTREES");
        terminal.wait_for("other-tree");
        terminal
    }

    /// The subcommand of every git started so far.
    fn started(&self) -> Vec<String> {
        fs::read_to_string(&self.log)
            .expect("the log")
            .lines()
            .map(|line| subcommand(&line.split('\u{1f}').collect::<Vec<_>>()))
            .collect()
    }

    /// Every file of the repository and its other worktree, `.git` included, byte for byte.
    fn snapshot(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        read_tree(&self.repository, &mut files);
        read_tree(&self.other_tree(), &mut files);
        files
    }

    /// Every path that is not as it was in `before`.
    fn changed_since(&self, before: &BTreeMap<PathBuf, Vec<u8>>) -> Vec<PathBuf> {
        let after = self.snapshot();
        let paths: BTreeSet<_> = before.keys().chain(after.keys()).collect();
        let changed = paths
            .into_iter()
            .filter(|path| before.get(*path) != after.get(*path));
        changed.cloned().collect()
    }

    fn was_called_over_the_network(&self) -> bool {
        self.remote.accept().is_ok()
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    fs::write(path, content).expect("write");
}

/// Leaves the bytes as they are: a git that may write now refreshes the index.
fn set_a_new_time(path: &Path) {
    let earlier = SystemTime::now() - Duration::from_secs(1000);
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(earlier))
        .expect("a new time");
}

/// The real git, past the shim, as the person who works in `directory`.
///
/// Without the option a commit leaves a process behind, whose lock in `.git/objects` can come and
/// go while a test reads the repository. The option is not for hiroen, which gets its own git.
fn git_in(directory: &Path, arguments: &[&str]) {
    let output = Command::new(which_git())
        .current_dir(directory)
        .envs(isolation())
        .args(["-c", "maintenance.auto=false"])
        .args(arguments)
        .output()
        .expect("git starts");
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Two functions. Only the second one is another with another number.
fn source(number: u32) -> String {
    (1..=40)
        .map(|line| match line {
            10 => "fn rest() {\n".into(),
            11 => "    sit_down();\n".into(),
            19 => "fn paint() {\n".into(),
            20 => format!("    let step = {number};\n"),
            12 | 21 => "}\n".into(),
            _ => format!("// line {line}\n"),
        })
        .collect()
}

fn isolation() -> Vec<(&'static str, OsString)> {
    [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "mei"),
        ("GIT_AUTHOR_EMAIL", "mei@example.com"),
        ("GIT_COMMITTER_NAME", "mei"),
        ("GIT_COMMITTER_EMAIL", "mei@example.com"),
        // Long ago, so that no age changes while a test runs.
        ("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z"),
        ("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z"),
        // A folder that does not exist, so that nobody's own configuration changes a test.
        ("XDG_CONFIG_HOME", "/nonexistent"),
    ]
    .map(|(name, value)| (name, value.into()))
    .into()
}

fn which_git() -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").expect("PATH"))
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .expect("git on PATH")
}

/// The first argument that is neither an option nor the value of `-C` or `-c`.
fn subcommand(arguments: &[&str]) -> String {
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match *argument {
            "-C" | "-c" => {
                rest.next();
            }
            option if option.starts_with('-') => {}
            name => return name.to_owned(),
        }
    }
    arguments.join(" ")
}

fn read_tree(directory: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(directory).expect("readdir") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        if entry.file_type().expect("its type").is_dir() {
            files.insert(path.clone(), Vec::new());
            read_tree(&path, files);
        } else {
            files.insert(path.clone(), fs::read(&path).expect("read"));
        }
    }
}

/// Every key hiroen knows except the ones that open, go back or leave, `?` included. The last ones
/// select the first row and copy it.
const KEYS_THAT_STAY: [&str; 13] = [
    key::DOWN,
    key::DOWN,
    key::UP,
    key::TAB,
    key::BACK_TAB,
    key::PAGE_DOWN,
    key::PAGE_UP,
    "j",
    "k",
    " ",
    "G",
    "g",
    "y",
];

/// Those that work while a person types. The last one selects the first row if there is one section.
const KEYS_THAT_ARE_NO_TEXT: [&str; 6] = [
    key::DOWN,
    key::PAGE_DOWN,
    key::TAB,
    key::UP,
    key::PAGE_UP,
    key::BACK_TAB,
];

/// Returns when hiroen has handled every key. Each message replaces the other one, so neither can
/// be left over from an earlier page.
fn press_all(terminal: &mut Terminal) {
    // A page that is loading shows its header already, but has no row to move to or to copy.
    terminal.wait_until("a selected row", |page| page.contains('▎'));
    for key in KEYS_THAT_STAY {
        terminal.press(key);
    }
    terminal.wait_for("Copied");
    terminal.press("r");
    terminal.wait_for("Refreshed");
    visit_the_list_of_keys(terminal, "?");
}

/// Presses the keys that move, copy or open, which find nothing to select on the list, and leaves it
/// with `back`. The same row of the page has to be selected then.
fn visit_the_list_of_keys(terminal: &mut Terminal, back: &str) {
    let selected = terminal.selected();
    terminal.press("?");
    terminal.wait_for("› KEYS");
    for key in KEYS_THAT_STAY.into_iter().chain([key::RIGHT, "l", "\r"]) {
        terminal.press(key);
    }
    terminal.press(back);
    // The list has no selected row, so this one is on the page again.
    terminal.wait_until("a selected row", |page| page.contains('▎'));
    assert_eq!(terminal.selected(), selected);
}

/// Moves to the first row that contains `text`. The whole page has to be on the screen.
fn select(terminal: &mut Terminal, text: &str) {
    loop {
        let page = terminal.text();
        let line_of = |text| page.lines().position(|line| line.contains(text));
        let target = line_of(text).unwrap_or_else(|| panic!("no row with {text}:\n{page}"));
        let selected = line_of("▎").unwrap_or_else(|| panic!("nothing is selected:\n{page}"));
        let key = match target.cmp(&selected) {
            Ordering::Less => key::UP,
            Ordering::Equal => return,
            Ordering::Greater => key::DOWN,
        };
        let before = terminal.selected();
        terminal.press(key);
        terminal.wait_until("another selected row", |page| {
            let selected = page.lines().find(|line| line.contains('▎'));
            selected.is_some_and(|line| line.trim() != before)
        });
    }
}

#[test]
fn every_key_on_every_page_leaves_the_repository_as_it_was() {
    let fixture = Fixture::new();
    let before = fixture.snapshot();

    let mut terminal = fixture.open();
    press_all(&mut terminal);

    // The only key that asks git on the list of keys too.
    terminal.press("?");
    terminal.wait_for("› KEYS");
    terminal.press("r");
    terminal.wait_for("Refreshed");
    terminal.press("?");
    terminal.wait_for("WORKTREES");

    // Changes: a tracked file, a staged one and a new one.
    for (row, shown) in [
        ("lib.rs", "let step = 61"),
        ("staged.txt", "+ staged"),
        ("新しい部屋", "ふたつ"),
    ] {
        select(&mut terminal, row);
        terminal.press(key::RIGHT);
        terminal.wait_for(shown);
        press_all(&mut terminal);
        terminal.press(key::LEFT);
        terminal.wait_for("WORKTREES");
    }

    // A commit, then a diff in it.
    select(&mut terminal, "広縁に椅子");
    terminal.press("\r");
    terminal.wait_for("FILES");
    press_all(&mut terminal);
    terminal.press("l");
    terminal.wait_for("三");
    press_all(&mut terminal);
    terminal.press("h");
    terminal.wait_for("FILES");
    terminal.press(key::ESCAPE);
    terminal.wait_for("WORKTREES");

    // The whole history.
    select(&mut terminal, "all 61 commits");
    terminal.press(key::RIGHT);
    terminal.wait_until("the history", |screen| screen.contains("step 40"));
    press_all(&mut terminal);
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");

    // Branches: diverged with a diff, merged, and the base.
    select(&mut terminal, "side-work  docs");
    terminal.press(key::RIGHT);
    terminal.wait_for("COMMITS ONLY HERE");
    press_all(&mut terminal);
    select(&mut terminal, "side.md");
    terminal.press(key::RIGHT);
    terminal.wait_for("# side");
    press_all(&mut terminal);
    terminal.press(key::LEFT);
    terminal.wait_for("COMMITS ONLY HERE");
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");
    select(&mut terminal, "merged-work  feat");
    terminal.press(key::RIGHT);
    terminal.wait_for("ALREADY IN MAIN");
    press_all(&mut terminal);
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");

    // Worktrees: the one hiroen runs in, then the other one with a diff of each change in it, its
    // commit with a diff, and the diff since the base.
    select(&mut terminal, "● main  /");
    terminal.press(key::RIGHT);
    terminal.wait_for("WORKTREE  main");
    press_all(&mut terminal);
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");
    select(&mut terminal, "/other-tree");
    terminal.press(key::RIGHT);
    terminal.wait_for("CHANGED SINCE MAIN");
    press_all(&mut terminal);
    for (row, shown) in [
        ("src/lib.rs", "only on disk"),
        ("zabuton.txt", "two cushions"),
        ("窓.txt", "庭が見える"),
    ] {
        select(&mut terminal, row);
        terminal.press(key::RIGHT);
        terminal.wait_for(shown);
        press_all(&mut terminal);
        terminal.press(key::LEFT);
        terminal.wait_for("CHANGED SINCE MAIN");
    }
    select(&mut terminal, "work beside main");
    terminal.press(key::RIGHT);
    terminal.wait_for("FILES");
    press_all(&mut terminal);
    terminal.press(key::RIGHT);
    terminal.wait_for("in the commit");
    press_all(&mut terminal);
    terminal.press(key::LEFT);
    terminal.wait_for("FILES");
    terminal.press(key::LEFT);
    terminal.wait_for("CHANGED SINCE MAIN");
    select(&mut terminal, "+2 −0");
    terminal.press(key::RIGHT);
    terminal.wait_for("in the commit");
    press_all(&mut terminal);
    terminal.press(key::LEFT);
    terminal.wait_for("CHANGED SINCE MAIN");
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");

    // A search, and from there a file with all it leads to, and a file without a commit.
    terminal.press("/lib.rs");
    terminal.wait_for("FILES 1");
    for key in KEYS_THAT_ARE_NO_TEXT {
        terminal.press(key);
    }
    terminal.press(key::RIGHT);
    terminal.wait_for("COMMITS 60");
    terminal.wait_for("FUNCTIONS 2");
    press_all(&mut terminal);
    for (row, shown) in [
        ("+1 −1", "let step = 61"),
        ("feat: step 60", "let step = 60"),
        ("all 60 commits", "feat: step 40"),
    ] {
        select(&mut terminal, row);
        terminal.press(key::RIGHT);
        terminal.wait_for(shown);
        press_all(&mut terminal);
        terminal.press(key::LEFT);
        terminal.wait_for("FUNCTIONS 2");
    }
    terminal.press("/no such step");
    terminal.wait_for("Nothing matches");
    terminal.press(key::ESCAPE);
    terminal.wait_for("COMMITS 60");

    // A function and one of its commits.
    select(&mut terminal, "paint");
    terminal.press(key::RIGHT);
    terminal.wait_for("› FUNCTION  paint");
    terminal.wait_for("COMMITS 60");
    press_all(&mut terminal);
    terminal.press(key::RIGHT);
    terminal.wait_for("let step = 60");
    press_all(&mut terminal);
    terminal.press(key::LEFT);
    terminal.wait_for("› FUNCTION  paint");
    terminal.press(key::LEFT);
    terminal.wait_for("FUNCTIONS 2");
    terminal.press(key::LEFT);
    terminal.wait_for("Search lib.rs█");
    terminal.press(&"\x7f".repeat(6));
    terminal.press("部屋");
    terminal.wait_for("Search 部屋█");
    terminal.wait_for("FILES 1");
    terminal.press(key::RIGHT);
    terminal.wait_for("This file has no commit yet");
    terminal.press(key::LEFT);
    terminal.wait_for("Search 部屋█");

    // Past at least one refresh that nobody asked for, which reads for the search too.
    terminal.settle(Duration::from_millis(5500));
    terminal.press(key::ESCAPE);
    terminal.wait_for("WORKTREES");
    terminal.press("q");
    assert!(terminal.wait_for_exit().success());

    assert_only_read(&fixture, &before);
}

/// Nothing has changed since `before`, nobody was called, and git was started only to read.
fn assert_only_read(fixture: &Fixture, before: &BTreeMap<PathBuf, Vec<u8>>) {
    assert_eq!(fixture.changed_since(before), [] as [PathBuf; 0]);
    assert!(!fixture.was_called_over_the_network());

    // By name. A new kind of read has to be added here on purpose.
    let known = [
        "--version",
        "version",
        "rev-parse",
        "status",
        "diff",
        "for-each-ref",
        "worktree",
        "ls-files",
        "log",
        "rev-list",
        "merge-base",
        "show",
        "hash-object",
        "ls-tree",
        "cat-file",
        "diff-tree",
        "symbolic-ref",
    ];
    for name in fixture.started() {
        assert!(known.contains(&name.as_str()), "unexpected: git {name}");
    }
}

/// Presses `H` on the first row with `text`, waits for what it `opens`, and goes back to that row.
fn visit_the_history(terminal: &mut Terminal, text: &str, opens: &str) {
    select(terminal, text);
    // The page of a file can have a row with the same text, so the header counts too.
    let place = |page: &str| {
        let row = page.lines().find(|line| line.contains('▎'));
        let header = page.lines().next();
        [header, row].map(|line| line.map(|line| line.trim().to_owned()))
    };
    let before = place(&terminal.text());
    terminal.press("H");
    terminal.wait_for(opens);
    terminal.press(key::LEFT);
    terminal.wait_until("the row it came from", |page| place(page) == before);
}

/// From each kind of list, and from the diffs in them.
#[test]
fn the_history_of_any_row_leaves_the_repository_as_it_was() {
    let fixture = Fixture::new();
    let before = fixture.snapshot();
    let mut terminal = fixture.open();

    // Changes, and a line that the last commit has in a function.
    visit_the_history(&mut terminal, "lib.rs", "COMMITS 60");
    visit_the_history(&mut terminal, "staged.txt", "This file has no commit yet");
    visit_the_history(&mut terminal, "新しい部屋", "This file has no commit yet");
    select(&mut terminal, "lib.rs");
    terminal.press(key::RIGHT);
    terminal.wait_for("let step = 61");
    visit_the_history(&mut terminal, "// line 18", "COMMITS 60");
    visit_the_history(&mut terminal, "let step = 61", "› FUNCTION  paint");
    select(&mut terminal, "let step = 60");
    terminal.press("H");
    terminal.wait_for("› FUNCTION  paint");
    terminal.press("H");
    terminal.wait_for("FUNCTIONS 2");
    for shown in ["› FUNCTION  paint", "@@", "WORKTREES"] {
        terminal.press(key::LEFT);
        terminal.wait_for(shown);
    }

    // A file of a commit, and a line of it.
    select(&mut terminal, "広縁に椅子");
    terminal.press(key::RIGHT);
    terminal.wait_for("FILES");
    visit_the_history(&mut terminal, "障子.txt", "COMMITS 1");
    terminal.press(key::RIGHT);
    terminal.wait_for("三");
    visit_the_history(&mut terminal, "三", "COMMITS 1");
    terminal.press(key::LEFT);
    terminal.wait_for("FILES");
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");

    // A branch and a worktree, each with a file that HEAD never had.
    select(&mut terminal, "side-work  docs");
    terminal.press("H");
    terminal.wait_for("No history here: this row names no file");
    terminal.press(key::RIGHT);
    terminal.wait_for("COMMITS ONLY HERE");
    select(&mut terminal, "side.md");
    terminal.press("H");
    terminal.wait_for("No history here: HEAD never had this file");
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");
    select(&mut terminal, "/other-tree");
    terminal.press(key::RIGHT);
    terminal.wait_for("CHANGED SINCE MAIN");
    visit_the_history(&mut terminal, "+1 −0", "COMMITS 60");
    visit_the_history(&mut terminal, "+2 −0", "COMMITS 60");
    terminal.press("g");
    terminal.press(key::RIGHT);
    terminal.wait_for("only on disk");
    visit_the_history(&mut terminal, "only on disk", "COMMITS 60");

    terminal.press("q");
    assert!(terminal.wait_for_exit().success());
    assert_only_read(&fixture, &before);
}

/// In either work tree, the new time of one unchanged file is enough for git to write. The option
/// leaves only that: git would otherwise add the untracked cache to the index.
#[test]
fn an_ordinary_git_status_would_have_changed_the_fixture() {
    let fixture = Fixture::new();
    for (tree, index) in [
        (fixture.repository.clone(), ".git/index"),
        (fixture.other_tree(), ".git/worktrees/other-tree/index"),
    ] {
        let before = fixture.snapshot();
        git_in(&tree, &["-c", "core.untrackedCache=keep", "status"]);
        let index = fixture.repository.join(index);
        assert_eq!(fixture.changed_since(&before), [index]);
    }
}

#[test]
fn a_key_starts_git_only_to_open_a_page() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    // The next refresh is at least five seconds away from this one.
    terminal.press("r");
    terminal.wait_for("Refreshed");
    let before = fixture.started().len();

    for key in [
        key::DOWN,
        key::UP,
        key::TAB,
        key::BACK_TAB,
        key::PAGE_DOWN,
        key::PAGE_UP,
        "G",
        "g",
        "y",
        "j",
        "k",
        " ",
        "x",
    ] {
        for _ in 0..5 {
            terminal.press(key);
        }
    }
    terminal.press("g");
    terminal.settle(Duration::from_millis(300));
    visit_the_list_of_keys(&mut terminal, "?");
    terminal.settle(Duration::from_millis(100));
    assert_eq!(fixture.started()[before..], [] as [String; 0]);

    terminal.press(key::RIGHT);
    terminal.wait_for("@@");
    terminal.press(key::LEFT);
    terminal.wait_for("WORKTREES");
    terminal.settle(Duration::from_millis(100));
    // The patch, and whether there is a commit to compare with.
    let mut started = fixture.started().split_off(before);
    started.sort();
    assert_eq!(started, ["diff", "for-each-ref"]);
}

#[test]
fn a_search_asks_git_once_and_its_letters_ask_nothing() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    // The next refresh is at least five seconds away from this one.
    terminal.press("r");
    terminal.wait_for("Refreshed");
    let started_since = |before: usize| {
        let mut started = fixture.started().split_off(before);
        started.sort();
        started
    };
    let before = fixture.started().len();
    terminal.press("/l");
    terminal.wait_for("FILES");
    terminal.settle(Duration::from_millis(100));
    assert_eq!(started_since(before), ["for-each-ref", "log", "ls-files"]);

    let before = fixture.started().len();
    for text in ["i", "b", ".", "rs", "\x7f\x7f", "rs"] {
        terminal.press(text);
        terminal.settle(Duration::from_millis(20));
    }
    for key in KEYS_THAT_ARE_NO_TEXT {
        terminal.press(key);
    }
    terminal.wait_for("Search lib.rs█");
    terminal.settle(Duration::from_millis(300));
    assert_eq!(started_since(before), [] as [String; 0]);

    terminal.press(key::RIGHT);
    terminal.wait_for("COMMITS 60");
    terminal.wait_for("FUNCTIONS 2");
    terminal.press(key::LEFT);
    terminal.wait_for("Search lib.rs█");
    terminal.press(key::ESCAPE);
    terminal.wait_for("WORKTREES");
    terminal.settle(Duration::from_millis(100));
    // The commits and the functions of the file, each from HEAD.
    assert_eq!(
        started_since(before),
        ["cat-file", "for-each-ref", "for-each-ref", "log", "ls-tree"]
    );
}

#[test]
fn left_returns_to_the_row_that_was_opened() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    let headings: Vec<_> = ["CHANGES", "COMMITS", "BRANCHES", "WORKTREES"]
        .map(|heading| terminal.text().find(heading).expect(heading))
        .into();
    assert!(headings.is_sorted(), "{headings:?}");

    for (row, inside) in [
        ("新しい部屋", "ふたつ"),
        ("feat: step 58", "FILES"),
        ("side-work  docs", "COMMITS ONLY HERE"),
        ("/other-tree", "WORKTREE  tree-work"),
    ] {
        select(&mut terminal, row);
        let selected = terminal.selected();
        terminal.press(key::RIGHT);
        terminal.wait_for(inside);
        terminal.press(key::LEFT);
        terminal.wait_for("WORKTREES");
        assert_eq!(terminal.selected(), selected);
    }
}

#[test]
fn the_list_of_keys_leads_back_to_the_same_row_of_every_page() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    for (row, inside, lower) in [
        ("lib.rs", "@@", "let step = 61"),
        ("feat: step 58", "FILES", "src/lib.rs"),
        ("side-work  docs", "COMMITS ONLY HERE", "side.md"),
        ("/other-tree", "CHANGED SINCE MAIN", "窓.txt"),
    ] {
        select(&mut terminal, row);
        for back in ["?", key::LEFT, key::ESCAPE] {
            visit_the_list_of_keys(&mut terminal, back);
        }
        terminal.press(key::RIGHT);
        terminal.wait_for(inside);
        select(&mut terminal, lower);
        for back in ["?", key::LEFT, key::ESCAPE] {
            visit_the_list_of_keys(&mut terminal, back);
        }
        terminal.press(key::LEFT);
        terminal.wait_for("WORKTREES");
    }
}

/// The rows differ only in their counts, so the lower one is reached by its section.
#[test]
fn a_path_that_is_committed_and_changed_again_opens_from_either_row() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    select(&mut terminal, "/other-tree");
    terminal.press(key::RIGHT);
    terminal.wait_for("CHANGED SINCE MAIN");

    for (tabs, counts, inside, elsewhere) in [
        (0, "+1 −0", "only on disk", "in the commit"),
        (2, "+2 −0", "in the commit", "only on disk"),
    ] {
        terminal.press("g");
        for _ in 0..tabs {
            terminal.press(key::TAB);
        }
        terminal.wait_until("the row of the file", |page| {
            let selected = page.lines().find(|line| line.contains('▎'));
            selected.is_some_and(|line| line.contains("src/lib.rs") && line.contains(counts))
        });
        let selected = terminal.selected();
        terminal.press(key::RIGHT);
        terminal.wait_for(inside);
        assert!(!terminal.text().contains(elsewhere), "{}", terminal.text());
        terminal.press(key::LEFT);
        terminal.wait_for("CHANGED SINCE MAIN");
        assert_eq!(terminal.selected(), selected);
    }
}

#[test]
fn japanese_names_keep_the_right_column_in_line() {
    let fixture = Fixture::new();
    let terminal = fixture.open();
    let changes = ["lib.rs", "staged.txt", "障子.txt", "新しい部屋"]
        .map(|row| terminal.last_filled_column(row));
    assert_eq!(changes, [changes[0]; 4]);
    let commits = ["広縁に椅子", "feat: step 60"].map(|row| terminal.last_filled_column(row));
    assert_eq!(commits, [changes[0]; 2]);
}

#[test]
fn japanese_files_and_commits_are_found_and_stay_in_line() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    let edge = terminal.last_filled_column("feat: step 60");
    terminal.press("/障子");
    terminal.wait_for("Search 障子█");
    terminal.wait_for("FILES 1");
    assert!(terminal.selected().ends_with("縁側/障子.txt"));
    terminal.press("\x7f\x7f広縁　FEAT");
    terminal.wait_for("COMMITS 1");
    assert_eq!(terminal.last_filled_column("広縁に椅子"), edge);
    // Beside a commit in Latin letters.
    terminal.press(&"\x7f".repeat(7));
    terminal.press("feat");
    terminal.wait_for("COMMITS 61");
    let commits = ["広縁に椅子", "feat: step 60"].map(|row| terminal.last_filled_column(row));
    assert_eq!(commits, [edge; 2]);
}

#[test]
fn y_hands_the_path_to_the_terminal() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    select(&mut terminal, "staged.txt");
    terminal.press("y");
    terminal.wait_for("Copied staged.txt");
    let written = String::from_utf8_lossy(&terminal.written).into_owned();
    // base64 of "staged.txt"
    assert!(written.contains("\x1b]52;c;c3RhZ2VkLnR4dA=="));
}

#[test]
fn outside_a_repository_it_says_why_and_ends() {
    let directory = TempDir::new().expect("a temporary directory");
    let isolation = isolation();
    let environment: Vec<_> = isolation
        .iter()
        .map(|(name, value)| (*name, value.as_os_str()))
        .collect();
    let mut terminal = Terminal::open(directory.path(), &environment);
    let status = terminal.wait_for_exit();
    terminal.settle(Duration::from_millis(100));
    assert_eq!(status.exit_code(), 1);
    assert!(
        terminal.text().contains("not a git repository"),
        "{}",
        terminal.text()
    );
    assert!(
        !terminal.written.windows(8).any(|w| w == b"\x1b[?1049h"),
        "it touched the screen"
    );
}

#[test]
fn a_failing_git_shows_on_the_screen_until_it_works_again() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    let head = fixture.repository.join(".git/HEAD");
    let hidden = fixture.repository.join(".git/HEAD.hidden");
    fs::rename(&head, &hidden).expect("hide HEAD");
    terminal.press("r");
    terminal.wait_for("not a git repository");
    assert!(
        terminal.text().contains("CHANGES"),
        "the last state is gone"
    );
    fs::rename(&hidden, &head).expect("restore HEAD");
    terminal.press("r");
    terminal.wait_until("the error to go", |screen| {
        !screen.contains("not a git repository")
    });
}

#[test]
fn it_ends_when_its_terminal_goes_away() {
    let fixture = Fixture::new();
    let mut terminal = fixture.open();
    terminal.hang_up();
    terminal.wait_for_exit();
}
