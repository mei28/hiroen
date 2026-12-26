//! A repository made by hand, and a session that shows it through App alone.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use hiroen::{
    app::{Action, App, Effect, LoadId, Now},
    git::GitError,
    model::*,
    theme::{Palette, Theme},
    ui,
};
use ratatui::{Terminal, backend::TestBackend, layout::Rect, style::Style};

pub const NOW: Timestamp = 1_800_000_000;
pub const MINUTE: i64 = 60;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;

pub fn sha(seed: &str) -> Sha {
    Sha::new(format!("{seed:0<40}"))
}

pub fn file(path: &str, kind: ChangeKind, added: u32, removed: u32) -> ChangedFile {
    ChangedFile {
        path: RepoPath::new(path),
        old_path: None,
        kind,
        staged: false,
        churn: Churn::Lines { added, removed },
    }
}

pub fn commit(short: &str, age: i64, subject: &str) -> Commit {
    Commit {
        sha: sha(short),
        short: short.into(),
        parents: vec![sha("0")],
        author: "mei".into(),
        time: NOW - age,
        refs: vec![],
        subject: subject.into(),
    }
}

pub fn branch(name: &str, age: i64, subject: &str, standing: Standing) -> Branch {
    Branch {
        name: name.into(),
        tip: sha(name),
        time: NOW - age,
        subject: subject.into(),
        current: false,
        standing,
    }
}

pub fn diverged(ahead: u32, behind: u32) -> Standing {
    Standing::Diverged(Divergence { ahead, behind })
}

pub fn worktree(path: &str, branch: &str, changes: usize, ahead: u32, age: i64) -> Worktree {
    Worktree {
        path: PathBuf::from(path),
        branch: Some(branch.into()),
        current: false,
        state: WorktreeState::Ready {
            changes,
            divergence: Some(Divergence { ahead, behind: 0 }),
            time: Some(NOW - age),
        },
    }
}

pub fn line(kind: LineKind, old: u32, new: u32, text: &str) -> PatchLine {
    PatchLine {
        kind,
        old,
        new,
        text: text.into(),
        emphasis: vec![],
    }
}

/// The repository of the mock.
pub fn overview() -> Overview {
    let mut changes = vec![
        file(
            ".config/nix/pkgs/rex-explorer-float.patch",
            ChangeKind::Modified,
            235,
            17,
        ),
        file(
            ".config/nix/pkgs/rex-explorer.nix",
            ChangeKind::Modified,
            2,
            1,
        ),
        file(".config/rex/explorer.lua", ChangeKind::Modified, 4, 1),
        file(".config/rex/float.lua", ChangeKind::Modified, 37, 11),
        file("docs/rex.md", ChangeKind::Modified, 7, 1),
        file(".config/rex/git.lua", ChangeKind::Untracked, 21, 0),
    ];
    changes[1].staged = true;
    let mut recent = vec![
        commit(
            "c710ad5",
            65 * MINUTE,
            "perf(rex): cut the needless work behind ctrl+q g",
        ),
        commit(
            "9aeac56",
            2 * HOUR,
            "feat(rex): open DiffDeck on ctrl+q g outside a repository",
        ),
        commit(
            "90c42bc",
            2 * HOUR,
            "refactor(rex): let other actions ask git and toggle DiffDeck",
        ),
        commit(
            "5183bda",
            2 * HOUR,
            "feat(rex): open Rex Explorer's Git view on ctrl+q g",
        ),
        commit(
            "7f9ccd2",
            3 * HOUR,
            "refactor(rex): move the float toggle out of diffdeck.lua",
        ),
        commit(
            "84b38cc",
            20 * HOUR,
            "feat(skills): lead kenq with the research flow",
        ),
        commit(
            "f292bff",
            20 * HOUR,
            "fix(skills): make kenq raise one point at a time",
        ),
        commit(
            "3d92db6",
            20 * HOUR,
            "docs(readme): describe kenq as a companion",
        ),
    ];
    recent[0].refs = vec![RefLabel::Local("main".into())];
    recent[1].refs = vec![RefLabel::Remote("origin/main".into())];
    let mut main = branch(
        "main",
        65 * MINUTE,
        "perf(rex): cut the needless work",
        Standing::Base,
    );
    main.current = true;
    let mut here = worktree("/home/mei/dotfiles", "main", 6, 0, HOUR + 40 * MINUTE);
    here.current = true;
    Overview {
        head: Head::Branch {
            name: "main".into(),
            upstream: Some(Divergence {
                ahead: 1,
                behind: 0,
            }),
        },
        changes,
        commit_total: 1335,
        recent,
        branches: vec![
            main,
            branch(
                "feat/copilot-native-lsp",
                270 * DAY,
                "feat(nvim): add :LspInfo",
                Standing::Merged,
            ),
            branch(
                "remote-nix",
                425 * DAY,
                "fix: adjust ShellCheck severity",
                Standing::Merged,
            ),
            branch("ebi", 608 * DAY, "update", diverged(2, 522)),
            branch("wez", 730 * DAY, "update", diverged(1, 571)),
        ],
        worktrees: vec![
            here,
            worktree(
                "/home/mei/dotfiles/.bonsai/i12-yazi-float",
                "i12-yazi-float",
                3,
                2,
                4 * MINUTE,
            ),
            worktree(
                "/home/mei/dotfiles/.bonsai/i13-herdrex-trial",
                "i13-herdrex-trial",
                0,
                5,
                26 * MINUTE,
            ),
        ],
    }
}

pub fn patch() -> Patch {
    let mut removed = line(LineKind::Removed, 10, 10, "    let width = 80;");
    removed.emphasis.push(16..18);
    let mut added = line(LineKind::Added, 11, 10, "    let width = 120;");
    added.emphasis.push(16..19);
    Patch {
        hunks: vec![
            Hunk {
                new_start: 9,
                context: "fn paint(".into(),
                lines: vec![
                    line(LineKind::Context, 9, 9, "fn paint() {"),
                    removed,
                    added,
                    line(LineKind::Context, 11, 11, "\tdraw(width);"),
                ],
            },
            Hunk {
                new_start: 40,
                context: String::new(),
                lines: vec![
                    line(LineKind::Context, 40, 40, "}"),
                    line(LineKind::Added, 41, 41, "// end"),
                    line(LineKind::Added, 41, 42, "// of file"),
                ],
            },
        ],
        notes: vec![],
        truncated: false,
    }
}

/// What git would answer. A test changes `overview`, `patch` or `failure` and refreshes.
pub struct World {
    pub overview: Overview,
    pub patch: Patch,
    /// The body and the files of every commit.
    pub message: String,
    pub files: Vec<ChangedFile>,
    pub failure: Option<GitError>,
}

impl World {
    pub fn new() -> Self {
        Self {
            overview: overview(),
            patch: patch(),
            message: "Each arrow key started four commands.\n\nThe patch drops both.".into(),
            files: vec![
                file(".config/rex/float.lua", ChangeKind::Modified, 37, 11),
                file("docs/rex.md", ChangeKind::Added, 7, 0),
            ],
            failure: None,
        }
    }

    pub fn answer(&self, query: &Query) -> Result<Answer, GitError> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        Ok(match query {
            Query::Overview => Answer::Overview(self.overview.clone()),
            Query::History => Answer::History(
                (0..60)
                    .map(|n| commit(&format!("{n:07}"), n * DAY, &format!("commit number {n}")))
                    .collect(),
            ),
            Query::Commit(sha) => {
                let mut commits = self.overview.recent.iter();
                Answer::Commit(CommitDetail {
                    commit: commits
                        .find(|commit| commit.sha == *sha)
                        .cloned()
                        .unwrap_or_else(|| commit(&sha.as_str()[..7], DAY, "a commit")),
                    body: self.message.clone(),
                    files: self.files.clone(),
                })
            }
            Query::Branch(name) => {
                let mut branches = self.overview.branches.iter();
                let branch = branches
                    .find(|branch| branch.name == *name)
                    .unwrap()
                    .clone();
                let is_diverged = matches!(branch.standing, Standing::Diverged(_));
                Answer::Branch(BranchDetail {
                    base: Some("main".into()),
                    commits: vec![
                        commit("a111111", 608 * DAY, "update"),
                        commit("b222222", 609 * DAY, "add ebi.nvim"),
                    ],
                    files: if is_diverged {
                        vec![file("nvim/lua/plugins/ebi.lua", ChangeKind::Added, 30, 0)]
                    } else {
                        vec![]
                    },
                    merge_base: is_diverged.then(|| sha("cafe")),
                    branch,
                })
            }
            Query::Diff(_) => Answer::Diff(self.patch.clone()),
        })
    }
}

/// App with a screen. Loads are answered at once, unless `hold` is set.
pub struct Session {
    pub app: App,
    pub world: World,
    pub terminal: Terminal<TestBackend>,
    pub start: Instant,
    pub elapsed: Duration,
    pub hold: bool,
    pub held: Vec<(LoadId, Query)>,
}

impl Session {
    pub fn open(world: World, width: u16, height: u16) -> Self {
        let mut session = Self::closed(world, width, height);
        session.refresh();
        session
    }

    /// Before the overview is asked for.
    pub fn closed(world: World, width: u16, height: u16) -> Self {
        let area = Rect::new(0, 0, width, height);
        let start = Instant::now();
        let now = Now {
            instant: start,
            unix: NOW,
        };
        Self {
            app: App::new("dotfiles", Some("/home/mei".into()), ui::body(area), now),
            world,
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            start,
            elapsed: Duration::ZERO,
            hold: false,
            held: vec![],
        }
    }

    pub fn now(&self) -> Now {
        Now {
            instant: self.start + self.elapsed,
            unix: NOW,
        }
    }

    /// Returns what is left to do outside: everything except answering loads.
    pub fn press(&mut self, action: Action) -> Vec<Effect> {
        let effects = self.app.apply(action, self.now());
        self.perform(effects)
    }

    pub fn press_all(&mut self, actions: impl IntoIterator<Item = Action>) {
        for action in actions {
            self.press(action);
        }
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.terminal.backend_mut().resize(width, height);
        self.app.resize(ui::body(Rect::new(0, 0, width, height)));
    }

    pub fn refresh(&mut self) {
        let effects = self.app.refresh();
        self.perform(effects);
    }

    fn perform(&mut self, mut effects: Vec<Effect>) -> Vec<Effect> {
        let mut rest = vec![];
        while let Some(effect) = effects.pop() {
            match effect {
                Effect::Load { load, query, .. } if self.hold => self.held.push((load, query)),
                Effect::Load { load, query, .. } => {
                    let answer = self.world.answer(&query);
                    effects.extend(self.app.receive(load, answer, self.now()));
                }
                other => rest.push(other),
            }
        }
        rest
    }

    /// Answers the loads that were held back, in the order they were asked.
    pub fn answer_held(&mut self) {
        for (load, query) in std::mem::take(&mut self.held) {
            let answer = self.world.answer(&query);
            let effects = self.app.receive(load, answer, self.now());
            self.perform(effects);
        }
    }

    pub fn theme() -> Theme {
        let mut palette = Palette {
            foreground: Some((0xf2, 0xe6, 0xc8)),
            background: Some((0x1a, 0x1a, 0x1a)),
            ..Palette::default()
        };
        palette.ansi[1] = Some((0xe8, 0x53, 0x4f));
        palette.ansi[2] = Some((0x8d, 0xba, 0x74));
        palette.ansi[3] = Some((0xd9, 0xa9, 0x3c));
        Theme::new(&palette, true)
    }

    pub fn draw(&mut self) {
        let now = self.now();
        let app = &self.app;
        self.terminal
            .draw(|frame| ui::draw(frame, &app.view(now), &Self::theme()))
            .unwrap();
    }

    /// The screen as text, each line without its trailing blanks.
    pub fn lines(&mut self) -> Vec<String> {
        self.draw();
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                let mut line = String::new();
                let mut x = 0;
                while x < buffer.area.width {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    x += u16::try_from(hiroen::text::width(symbol).max(1)).unwrap();
                }
                line.trim_end().to_owned()
            })
            .collect()
    }

    /// The text of the selected row, without the bar.
    pub fn selected(&mut self) -> String {
        let lines = self.lines();
        let mut marked = lines.iter().filter(|line| line.starts_with('▎'));
        let selected = marked.next().expect("a row is selected");
        assert!(marked.next().is_none(), "one row is selected: {lines:#?}");
        selected.trim_start_matches('▎').trim().to_owned()
    }

    pub fn style_at(&mut self, needle: &str) -> Style {
        let lines = self.lines();
        let (y, line) = lines
            .iter()
            .enumerate()
            .find(|(_, line)| line.contains(needle))
            .unwrap_or_else(|| panic!("no {needle:?} in {lines:#?}"));
        let x = hiroen::text::width(line.split(needle).next().unwrap());
        self.terminal.backend().buffer()[(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())]
            .style()
    }
}
