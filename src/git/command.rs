//! Starts git, read-only.

use std::{
    ffi::{OsStr, OsString},
    io::{self, Read as _},
    path::Path,
    process::{Command, Stdio},
    thread,
};

use super::GitError;
use crate::model::{RepoPath, Sha};

/// Every question hiroen asks git. A command that writes, or takes an argument that could make
/// it write, has no name here and therefore cannot be asked for.
#[derive(Clone, Copy, Debug)]
pub(super) enum Read<'a> {
    Version,
    TopLevel,
    Status,
    /// The files that differ from `since` on disk.
    WorkTreeFiles {
        since: Since<'a>,
    },
    /// HEAD, when it has a commit, and every branch and tag.
    Refs,
    Worktrees,
    /// Where git keeps this work tree's own files, and where the whole repository's.
    GitDirectories,
    /// The commits of `tip`, newest first.
    Log {
        tip: &'a Sha,
        without: Option<&'a Sha>,
        limit: Option<usize>,
    },
    CommitCount {
        tip: &'a Sha,
    },
    CommitTime {
        commit: &'a Sha,
    },
    /// Of every local branch.
    Divergences {
        base: &'a Sha,
    },
    Divergence {
        base: &'a Sha,
        tip: &'a Sha,
    },
    /// The name of the tree without a file. It depends on the hash the repository uses.
    EmptyTree,
    /// What git would call the content of these files.
    ContentNames {
        paths: &'a [&'a RepoPath],
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Since<'a> {
    LastCommit,
    /// Before the first commit, where HEAD does not resolve.
    EmptyTree(&'a Sha),
}

impl Since<'_> {
    fn revision(&self) -> &str {
        match self {
            Self::LastCommit => "HEAD",
            Self::EmptyTree(tree) => tree.as_str(),
        }
    }
}

/// Before the name of the command. Each setting closes a way in which the configuration of the
/// user or of the repository would make a reading command write, start a program or answer in
/// another form.
const GLOBAL_OPTIONS: [&str; 18] = [
    "--no-pager",
    "--literal-pathspecs",
    // A hook, or a daemon that git would start.
    "-c",
    "core.fsmonitor=false",
    // `true` would add the cache to the index.
    "-c",
    "core.untrackedCache=keep",
    // `git diff` rewrites the index when only the times of a file changed.
    "-c",
    "diff.autoRefreshIndex=false",
    "-c",
    "color.ui=false",
    // Starts gpg.
    "-c",
    "log.showSignature=false",
    "-c",
    "i18n.logOutputEncoding=UTF-8",
    "-c",
    "core.quotePath=false",
    "-c",
    "status.renames=true",
];

/// Inherited `GIT_` variables that say where the configuration is and how far to look for a
/// repository. All others are dropped: they would point git at another repository, write a
/// trace file, start a program or change the form of a patch.
const KEPT_VARIABLES: [&str; 4] = [
    "GIT_CONFIG",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_EXEC_PATH",
];

/// For every command that compares files. Without them the configuration could start a program
/// (`diff.external`, a textconv driver), or change what the parser reads.
const DIFF_OPTIONS: [&str; 9] = [
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--no-relative",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--submodule=short",
    "--find-renames",
    // No file of the user's decides the order.
    "-O/dev/null",
];

const LIST_FILES: [&str; 4] = ["--raw", "--numstat", "--no-abbrev", "-z"];

/// One [`crate::model::Commit`] without its refs. `-z` ends each with a NUL of its own.
const COMMIT_FORMAT: &str = "--format=tformat:%H%x00%h%x00%P%x00%an%x00%ct%x00%s";

const REF_FORMAT: &str = "--format=%(refname)%00%(objectname)%00%(*objectname)%00%(symref)%00\
     %(committerdate:unix)%00%(contents:subject)%00";

const VARIABLES: [(&str, &str); 7] = [
    // `git status` rewrites the index with fresh times otherwise.
    ("GIT_OPTIONAL_LOCKS", "0"),
    // A partial clone fetches a missing object otherwise.
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    // The configuration of the user can name a file or a socket for a trace.
    ("GIT_TRACE2", "0"),
    ("GIT_TRACE2_EVENT", "0"),
    ("GIT_TRACE2_PERF", "0"),
    ("LC_ALL", "C"),
];

impl Read<'_> {
    /// The command, for an error message.
    pub(super) fn name(self) -> String {
        self.arguments()[0].to_string_lossy().into_owned()
    }

    /// The command and its arguments.
    fn arguments(self) -> Vec<OsString> {
        match self {
            Read::Version => words(["version"]),
            Read::TopLevel => words(["rev-parse", "--show-toplevel"]),
            Read::Status => words([
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--ahead-behind",
                "--untracked-files=all",
            ]),
            Read::WorkTreeFiles { since } => [
                words(["diff"]),
                words(DIFF_OPTIONS),
                words(LIST_FILES),
                words(["--end-of-options", since.revision(), "--"]),
            ]
            .concat(),
            Read::Refs => words([
                "for-each-ref",
                "--include-root-refs",
                REF_FORMAT,
                "HEAD",
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ]),
            Read::Worktrees => words(["worktree", "list", "--porcelain", "-z"]),
            Read::GitDirectories => words([
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir",
            ]),
            Read::Log {
                tip,
                without,
                limit,
            } => {
                let limit = limit.map(|limit| format!("--max-count={limit}"));
                let without = without.map(|commit| format!("^{}", commit.as_str()));
                words(["log", "-z", "--no-color", COMMIT_FORMAT])
                    .into_iter()
                    .chain(limit.map(OsString::from))
                    .chain(words(["--end-of-options", tip.as_str()]))
                    .chain(without.map(OsString::from))
                    .chain(words(["--"]))
                    .collect()
            }
            Read::CommitCount { tip } => words([
                "rev-list",
                "--count",
                "--end-of-options",
                tip.as_str(),
                "--",
            ]),
            Read::CommitTime { commit } => words([
                "log",
                "--no-walk",
                "--format=%ct",
                "--end-of-options",
                commit.as_str(),
                "--",
            ]),
            Read::Divergences { base } => words([
                "for-each-ref",
                &format!("--format=%(refname)%00%(ahead-behind:{})%00", base.as_str()),
                "refs/heads",
            ]),
            Read::Divergence { base, tip } => words([
                "rev-list",
                "--left-right",
                "--count",
                "--end-of-options",
                &format!("{}...{}", tip.as_str(), base.as_str()),
                "--",
            ]),
            Read::EmptyTree => words(["hash-object", "-t", "tree", "--stdin"]),
            Read::ContentNames { paths } => [words(["hash-object", "--"]), names(paths)].concat(),
        }
    }
}

fn words<const N: usize>(words: [&str; N]) -> Vec<OsString> {
    words.map(OsString::from).into()
}

fn names(paths: &[&RepoPath]) -> Vec<OsString> {
    paths.iter().map(|path| path.as_os_str().into()).collect()
}

/// Runs git in `directory` until it has answered.
pub(super) fn run(directory: &Path, read: Read) -> Result<Vec<u8>, GitError> {
    let arguments = read.arguments();
    let failed = |message: String| GitError::Failed {
        command: read.name(),
        message,
    };
    let io_failed = |error: io::Error| failed(error.to_string());

    let inherited = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| is_dropped(name));
    let mut git = Command::new("git");
    for name in inherited {
        git.env_remove(name);
    }
    let mut child = git
        .envs(VARIABLES)
        .arg("-C")
        .arg(directory)
        .args(GLOBAL_OPTIONS)
        .args(&arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| GitError::Start(error.to_string()))?;
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        unreachable!("both are piped");
    };

    let mut answer = Vec::new();
    let mut complaint = Vec::new();
    // git blocks when one of the two pipes is full, so both are read at the same time.
    let (answered, complained) = thread::scope(|scope| {
        let complained = scope.spawn(|| stderr.read_to_end(&mut complaint));
        let answered = stdout.read_to_end(&mut answer);
        (answered, super::joined(complained))
    });
    let status = child.wait().map_err(io_failed)?;
    answered.map_err(io_failed)?;
    complained.map_err(io_failed)?;

    if status.success() {
        return Ok(answer);
    }
    let complaint = String::from_utf8_lossy(&complaint).trim().to_owned();
    Err(failed(if complaint.is_empty() {
        status.to_string()
    } else {
        complaint
    }))
}

fn is_dropped(variable: &OsStr) -> bool {
    let name = variable.as_encoded_bytes();
    name.starts_with(b"GIT_")
        && !KEPT_VARIABLES
            .iter()
            .any(|kept| name.starts_with(kept.as_bytes()))
}
