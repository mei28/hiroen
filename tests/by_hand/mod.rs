//! A repository made by hand.

use std::path::PathBuf;

use hiroen::{git::GitError, model::*};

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
        body: String::new(),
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
        work_tree: here.path.clone(),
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

/// The files in the index: those that the overview lists as changed, and two that did not change.
pub fn tracked() -> Vec<RepoPath> {
    let paths = [
        ".config/nix/pkgs/rex-explorer-float.patch",
        ".config/nix/pkgs/rex-explorer.nix",
        ".config/rex/explorer.lua",
        ".config/rex/float.lua",
        "docs/float/README.md",
        "docs/rex.md",
        "nvim/init.lua",
    ];
    paths.map(RepoPath::new).into()
}

/// Two commits that are too old for the overview.
pub fn older() -> Vec<Commit> {
    vec![
        Commit {
            body: "The lock of the last session was stale.\n\nSee the Float of 2019.".into(),
            ..commit("1d0cf2a", 30 * DAY, "fix(nvim): start again")
        },
        Commit {
            author: "Sakura Mori".into(),
            ..commit("fe11aa0", 40 * DAY, "docs(nvim): name the plugins")
        },
    ]
}

/// The history of a file that got its name in the second commit.
pub fn file_history() -> Vec<FileCommit> {
    let found = |commit, path: &str, old_path: Option<&str>| FileCommit {
        commit,
        path: RepoPath::new(path),
        old_path: old_path.map(RepoPath::new),
    };
    let [now, before] = [".config/rex/float.lua", ".config/rex/diffdeck.lua"];
    vec![
        found(
            commit("5183bda", 2 * HOUR, "feat(rex): float over the window"),
            now,
            None,
        ),
        found(
            commit("7f9ccd2", 3 * HOUR, "refactor(rex): move the float toggle"),
            now,
            Some(before),
        ),
        found(
            commit("84b38cc", 20 * HOUR, "feat(rex): open DiffDeck"),
            before,
            None,
        ),
    ]
}

pub fn function(name: &str, first: u32, last: u32) -> Function {
    Function {
        name: name.into(),
        lines: first..=last,
    }
}

/// A function that three commits changed. git lists another one between the last two, and follows more
/// lines than those of the function before that.
pub fn function_detail() -> FunctionDetail {
    let changed = |nth, commit| FunctionCommit {
        commit,
        nth,
        own_lines: (nth == 3).then_some(30..=52),
    };
    FunctionDetail {
        tip: sha("c710ad5"),
        path: RepoPath::new(".config/rex/float.lua"),
        function: function("toggle", 35, 60),
        commits: vec![
            changed(
                0,
                commit("5183bda", 2 * HOUR, "feat(rex): float over the window"),
            ),
            changed(
                1,
                commit("7f9ccd2", 3 * HOUR, "refactor(rex): move the float toggle"),
            ),
            changed(
                3,
                commit("1d0cf2a", 30 * DAY, "feat(rex): toggle one window"),
            ),
        ],
    }
}

/// A file with the same name on disk and in the last commit.
pub fn file_name(path: &str) -> FileName {
    FileName {
        path: RepoPath::new(path),
        committed_as: RepoPath::new(path),
    }
}

/// The page of the function of [`function_detail`].
pub fn to_the_function() -> Destination {
    let detail = function_detail();
    Destination::Function {
        file: file_name(".config/rex/float.lua"),
        seen: SeenFunction {
            version: sha("f10a7"),
            function: detail.function.clone(),
        },
        detail,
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

/// The way to the last commit of a worktree that has diverged.
pub fn lineage() -> Lineage {
    Lineage {
        standing: diverged(2, 2),
        base: Some("main".into()),
        commits: vec![
            commit("07d7601", 18 * HOUR, "feat(tea): choose the leaves"),
            commit("1ffd124", 3 * DAY, "feat(tea): set out two cups"),
        ],
        since_base: Some(SinceBase {
            merge_base: sha("cafe"),
            tip: sha("07d7601"),
            files: vec![file("src/tea.rs", ChangeKind::Added, 2, 0)],
        }),
    }
}

/// A patch that shares no line with [`patch`].
pub fn patch_between() -> Patch {
    Patch {
        hunks: vec![Hunk {
            new_start: 1,
            context: String::new(),
            lines: vec![
                line(LineKind::Added, 1, 1, "cups.set_out(2);"),
                line(LineKind::Added, 1, 2, "leaves.choose();"),
            ],
        }],
        ..Patch::default()
    }
}

/// What git would answer. A test changes one of the fields and refreshes.
#[derive(Clone)]
pub struct World {
    /// Its name in the header.
    pub repository: &'static str,
    pub overview: Overview,
    pub tracked: Vec<RepoPath>,
    /// The commits below the newest ones of the overview.
    pub older: Vec<Commit>,
    /// The commits of every file.
    pub file_history: Vec<FileCommit>,
    /// The functions of every file.
    pub functions: Result<Vec<SeenFunction>, GitError>,
    /// What every function has become, and its commits.
    pub function: Result<FunctionDetail, GitError>,
    /// Where every file and every line leads that git has to look for.
    pub destination: Result<Destination, GitError>,
    /// The changes of every worktree but the current one.
    pub elsewhere: Vec<ChangedFile>,
    /// Of every worktree.
    pub lineage: Lineage,
    pub patch: Patch,
    /// Between two commits that are not a commit and its parent.
    pub patch_between: Patch,
    /// The body and the files of every commit.
    pub message: String,
    pub files: Vec<ChangedFile>,
    pub failure: Option<GitError>,
}

impl World {
    pub fn new() -> Self {
        Self {
            repository: "dotfiles",
            overview: overview(),
            tracked: tracked(),
            older: older(),
            file_history: file_history(),
            functions: Ok(vec![]),
            function: Ok(function_detail()),
            destination: Ok(to_the_function()),
            elsewhere: vec![file("src/tea.rs", ChangeKind::Modified, 1, 0)],
            lineage: lineage(),
            patch: patch(),
            patch_between: patch_between(),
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
            Query::Contents => Answer::Contents(Contents {
                tracked: self.tracked.clone(),
                commits: [&self.overview.recent[..], &self.older].concat(),
            }),
            Query::History => Answer::History(
                (0..60)
                    .map(|n| commit(&format!("{n:07}"), n * DAY, &format!("commit number {n}")))
                    .collect(),
            ),
            Query::File { .. } | Query::FileCommits { .. } => {
                Answer::File(self.file_history.clone())
            }
            Query::Functions { .. } => Answer::Functions(self.functions.clone()?),
            Query::Function { .. } => Answer::Function(self.function.clone()?),
            Query::Commit(sha) => {
                let mut commits = self.overview.recent.iter().chain(&self.older);
                let found = commits.find(|commit| commit.sha == *sha).cloned();
                let found = found.unwrap_or_else(|| commit(&sha.as_str()[..7], DAY, "a commit"));
                Answer::Commit(CommitDetail {
                    commit: Commit {
                        body: self.message.clone(),
                        ..found
                    },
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
                    name: branch.name,
                    lineage: Lineage {
                        standing: branch.standing,
                        base: Some("main".into()),
                        commits: vec![
                            commit("a111111", 608 * DAY, "update"),
                            commit("b222222", 609 * DAY, "add ebi.nvim"),
                        ],
                        since_base: is_diverged.then(|| SinceBase {
                            merge_base: sha("cafe"),
                            tip: branch.tip,
                            files: vec![file("nvim/lua/plugins/ebi.lua", ChangeKind::Added, 30, 0)],
                        }),
                    },
                })
            }
            Query::Worktree(path) => {
                let mut worktrees = self.overview.worktrees.iter();
                let worktree = worktrees.find(|worktree| worktree.path == *path).unwrap();
                if worktree.state == WorktreeState::Missing {
                    let path = path.display();
                    return Err(GitError::Failed {
                        command: "status".into(),
                        message: format!("fatal: cannot change to '{path}': No such file"),
                    });
                }
                let changes = if worktree.current {
                    &self.overview.changes
                } else {
                    &self.elsewhere
                };
                Answer::Worktree(WorktreeDetail {
                    path: path.clone(),
                    branch: worktree.branch.clone(),
                    changes: changes.clone(),
                    lineage: self.lineage.clone(),
                })
            }
            Query::Diff(target) => Answer::Diff(match target.range {
                DiffRange::Between { .. } => self.patch_between.clone(),
                _ => self.patch.clone(),
            }),
            Query::HistoryOf(_) => Answer::HistoryOf(self.destination.clone()?),
        })
    }
}
