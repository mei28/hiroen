//! Starts git, read-only.

use std::{
    ffi::{OsStr, OsString},
    io::{self, Read as _},
    ops::RangeInclusive,
    path::Path,
    process::{Child, Command, Stdio},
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
    /// HEAD alone, when it has a commit.
    Head,
    Worktrees,
    /// The names in the index.
    TrackedFiles,
    /// Where git keeps this work tree's own files, and where the whole repository's.
    GitDirectories,
    /// The commits of `tip`, newest first.
    Log {
        tip: &'a Sha,
        without: Option<&'a Sha>,
        limit: Option<usize>,
    },
    /// Every commit of HEAD, newest first. Fails before the first one. It asks for no `tip`, so it can
    /// run beside the read that tells whether there is one.
    HeadLog,
    /// The commits of `tip` that changed one file, each with what it did to the file, and all merges.
    /// git goes on past a rename, and past a copy too.
    FileLog {
        tip: &'a Sha,
        path: &'a RepoPath,
    },
    /// The commits of `tip` that touched this name, or something in the folder with it, and renamed or
    /// deleted a file. Newest first, each with all files it renamed or deleted: only the whole commit
    /// tells where a file went that is gone under its name. A merge is compared with its first parent.
    Removals {
        tip: &'a Sha,
        name: &'a RepoPath,
        limit: Option<usize>,
    },
    /// The commits of `tip` that changed these lines of a file, past its renames and up to the one that
    /// added them. Not those that only moved them.
    LinesLog {
        tip: &'a Sha,
        path: &'a RepoPath,
        lines: &'a RangeInclusive<u32>,
    },
    /// The same commits, each with its parents among them and with what it did to the lines. git has no
    /// patch for a merge here.
    LinesPast {
        tip: &'a Sha,
        path: &'a RepoPath,
        lines: &'a RangeInclusive<u32>,
    },
    /// Some of these commits, each with its own parents and with what it did to the lines. `skip` leaves
    /// out the newest. git has no patch for a merge here.
    LinesPatches {
        tip: &'a Sha,
        path: &'a RepoPath,
        lines: &'a RangeInclusive<u32>,
        skip: usize,
        count: usize,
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
    /// One commit with its message and its files, against its first parent or nothing.
    Commit(&'a Sha),
    CommitPatch {
        commit: &'a Sha,
        paths: &'a [&'a RepoPath],
    },
    /// As [`Read::CommitPatch`], with `around` lines of the file on both sides of each change.
    TextPatch {
        commit: &'a Sha,
        paths: &'a [&'a RepoPath],
        around: u32,
    },
    /// The commits both descend from.
    MergeBases(&'a Sha, &'a Sha),
    FilesBetween {
        old: &'a Sha,
        new: &'a Sha,
    },
    PatchBetween {
        old: &'a Sha,
        new: &'a Sha,
        paths: &'a [&'a RepoPath],
    },
    WorkTreePatch {
        since: Since<'a>,
        paths: &'a [&'a RepoPath],
    },
    /// The entries of a commit that have one of these names. Without a name it would list them all.
    TreeEntries {
        commit: &'a Sha,
        paths: &'a [&'a RepoPath],
    },
    /// The content of a file, by its object name.
    FileContent(&'a Sha),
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
const GLOBAL_OPTIONS: [&str; 20] = [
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
    // `true` takes the marker away from an empty context line.
    "-c",
    "diff.suppressBlankEmpty=false",
    "-c",
    "status.renames=true",
];

/// Inherited `GIT_` variables that say where the configuration is and how far to look for the
/// repository at the start. All others are dropped: they would point git at another repository,
/// write a trace file, start a program or change the form of a patch.
const KEPT_VARIABLES: [&str; 4] = [
    "GIT_CONFIG",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_EXEC_PATH",
];

/// For every command that compares files. Without them the configuration could start a program
/// (`diff.external`, a textconv driver), or change what the parser reads.
const DIFF_OPTIONS: [&str; 8] = [
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--submodule=short",
    "--find-renames",
    // No file of the user's decides the order.
    "-O/dev/null",
];

const PATCH_OPTIONS: [&str; 3] = ["--patch", "--unified=3", "--inter-hunk-context=0"];

/// A function is text, also in a file that the attributes call binary. git before 2.54 ignored them
/// where it is asked for lines.
const AS_TEXT: &str = "--text";

/// git compares a merge with all parents at once or not at all, and a root commit with nothing only
/// when the configuration says so.
const COMMIT_OPTIONS: [&str; 2] = ["--diff-merges=first-parent", "--root"];

const LIST_FILES: [&str; 3] = ["--raw", "--numstat", "-z"];

/// One [`crate::model::Commit`] without its refs. `-z` ends each with a NUL of its own.
const COMMIT_FORMAT: &str = "--format=tformat:%H%x00%h%x00%P%x00%an%x00%ct%x00%s%x00%b";

/// A commit and its parents before its patch. No line of a patch starts with NUL.
const PATCH_FORMAT: &str = "--format=%x00%H%x00%P%x00";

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
                "--untracked-files=all",
            ]),
            Read::WorkTreeFiles { since } => {
                // Full names, to compare with those of `ContentNames`.
                let [raw, numstat, z] = LIST_FILES;
                let output = [raw, numstat, z, "--no-abbrev"];
                diff(output, &[since.revision()], &[])
            }
            Read::Refs => words([
                "for-each-ref",
                "--include-root-refs",
                REF_FORMAT,
                "HEAD",
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ]),
            Read::Head => words(["for-each-ref", "--include-root-refs", REF_FORMAT, "HEAD"]),
            Read::Worktrees => words(["worktree", "list", "--porcelain", "-z"]),
            // A file with a conflict has up to three entries.
            Read::TrackedFiles => words(["ls-files", "-z", "--deduplicate"]),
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
            } => log(tip.as_str(), without, limit),
            Read::HeadLog => log("HEAD", None, None),
            Read::FileLog { tip, path } => [
                words(["log", "-z", "--follow", COMMIT_FORMAT]),
                words(DIFF_OPTIONS),
                // Names a file in a merge only if it differs from that of every parent. The root commit
                // names its files only when the configuration says so.
                words(["--diff-merges=combined", "--root"]),
                words(["--raw", "--end-of-options", tip.as_str(), "--"]),
                names(&[path]),
            ]
            .concat(),
            Read::Removals { tip, name, limit } => [
                words(["log", "-z", COMMIT_FORMAT]),
                at_most(limit),
                words(DIFF_OPTIONS),
                // The first also lists what only a branch did that was merged.
                words(COMMIT_OPTIONS),
                words(["--full-diff", "--diff-filter=DR", "--raw"]),
                // The configuration can turn it on for a single name, and git then fails.
                words(["--no-follow"]),
                words(["--end-of-options", tip.as_str(), "--"]),
                names(&[name]),
            ]
            .concat(),
            // git lists branch by branch otherwise, and not by date as it does without `-L`.
            Read::LinesLog { tip, path, lines } => [
                words(["log", "-z", COMMIT_FORMAT]),
                words(DIFF_OPTIONS),
                words(["--no-patch", "--date-order"]),
                vec![lines_of(path, lines)],
                words(["--end-of-options", tip.as_str(), "--"]),
            ]
            .concat(),
            Read::LinesPast { tip, path, lines } => [
                words(["log", "--parents", PATCH_FORMAT]),
                words(DIFF_OPTIONS),
                words(PATCH_OPTIONS),
                words([AS_TEXT, "--date-order"]),
                vec![lines_of(path, lines)],
                words(["--end-of-options", tip.as_str(), "--"]),
            ]
            .concat(),
            Read::LinesPatches {
                tip,
                path,
                lines,
                skip,
                count,
            } => [
                words(["log", PATCH_FORMAT]),
                words(DIFF_OPTIONS),
                words(PATCH_OPTIONS),
                words([AS_TEXT, "--date-order"]),
                words([&format!("--skip={skip}"), &format!("--max-count={count}")]),
                vec![lines_of(path, lines)],
                words(["--end-of-options", tip.as_str(), "--"]),
            ]
            .concat(),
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
            Read::Commit(commit) => [
                words(["show", COMMIT_FORMAT]),
                words(COMMIT_OPTIONS),
                words(DIFF_OPTIONS),
                words(LIST_FILES),
                words(["--end-of-options", commit.as_str(), "--"]),
            ]
            .concat(),
            Read::CommitPatch { commit, paths } => [
                words(["show", "--format="]),
                words(COMMIT_OPTIONS),
                words(DIFF_OPTIONS),
                words(PATCH_OPTIONS),
                words(["--end-of-options", commit.as_str(), "--"]),
                names(paths),
            ]
            .concat(),
            Read::TextPatch {
                commit,
                paths,
                around,
            } => [
                words(["show", "--format="]),
                words(COMMIT_OPTIONS),
                words(DIFF_OPTIONS),
                words(PATCH_OPTIONS),
                words([AS_TEXT, &format!("--unified={around}")]),
                words(["--end-of-options", commit.as_str(), "--"]),
                names(paths),
            ]
            .concat(),
            // `git merge-base` fails when there is none. This prints nothing for it.
            Read::MergeBases(one, other) => words([
                "rev-parse",
                &format!("{}...{}", one.as_str(), other.as_str()),
            ]),
            Read::FilesBetween { old, new } => diff(LIST_FILES, &[old.as_str(), new.as_str()], &[]),
            Read::PatchBetween { old, new, paths } => {
                diff(PATCH_OPTIONS, &[old.as_str(), new.as_str()], paths)
            }
            Read::WorkTreePatch { since, paths } => diff(PATCH_OPTIONS, &[since.revision()], paths),
            // It takes `--` for a name after `--end-of-options`.
            Read::TreeEntries { commit, paths } => [
                words(["ls-tree", "-z", commit.as_str(), "--"]),
                names(paths),
            ]
            .concat(),
            // Runs no filter and no textconv unless it is told to.
            Read::FileContent(object) => words(["cat-file", "blob", object.as_str()]),
            Read::EmptyTree => words(["hash-object", "-t", "tree", "--stdin"]),
            Read::ContentNames { paths } => [words(["hash-object", "--"]), names(paths)].concat(),
        }
    }
}

fn log(tip: &str, without: Option<&Sha>, limit: Option<usize>) -> Vec<OsString> {
    let without = without.map(|commit| format!("^{}", commit.as_str()));
    words(["log", "-z", "--no-color", COMMIT_FORMAT])
        .into_iter()
        .chain(at_most(limit))
        .chain(words(["--end-of-options", tip]))
        .chain(without.map(OsString::from))
        .chain(words(["--"]))
        .collect()
}

/// The option for so many commits, or none.
fn at_most(limit: Option<usize>) -> Vec<OsString> {
    let limit = limit.map(|limit| format!("--max-count={limit}"));
    limit.into_iter().map(OsString::from).collect()
}

fn diff<const N: usize>(
    output: [&str; N],
    revisions: &[&str],
    paths: &[&RepoPath],
) -> Vec<OsString> {
    let revisions = revisions.iter().map(OsString::from).collect();
    [
        words(["diff"]),
        words(DIFF_OPTIONS),
        words(output),
        words(["--end-of-options"]),
        revisions,
        words(["--"]),
        names(paths),
    ]
    .concat()
}

/// `-L<first>,<last>:<path>`. git takes everything after the first colon for the name.
fn lines_of(path: &RepoPath, lines: &RangeInclusive<u32>) -> OsString {
    let mut option = OsString::from(format!("-L{},{}:", lines.start(), lines.end()));
    option.push(path.as_os_str());
    option
}

fn words<const N: usize>(words: [&str; N]) -> Vec<OsString> {
    words.map(OsString::from).into()
}

fn names(paths: &[&RepoPath]) -> Vec<OsString> {
    paths.iter().map(|path| path.as_os_str().into()).collect()
}

/// Runs git in `directory` until it has answered.
pub(super) fn run(directory: &Path, read: Read) -> Result<Vec<u8>, GitError> {
    run_at_most(directory, read, u64::MAX).map(|answer| answer.bytes)
}

pub(super) struct Answer {
    pub(super) bytes: Vec<u8>,
    /// git had more to say.
    pub(super) cut: bool,
}

/// Runs git in `directory` until it has answered, or stops it after `limit` bytes.
pub(super) fn run_at_most(directory: &Path, read: Read, limit: u64) -> Result<Answer, GitError> {
    let failed = |message: String| GitError::Failed {
        command: read.name(),
        message,
    };
    let io_failed = |error: io::Error| failed(error.to_string());

    let mut child = start(directory, read)?;
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        unreachable!("both are piped");
    };
    // git blocks when one of the two pipes is full, so both are read at the same time.
    let (answer, complaint) = thread::scope(|scope| {
        let complaint = scope.spawn(move || {
            let mut complaint = Vec::new();
            stderr.read_to_end(&mut complaint).map(|_| complaint)
        });
        let answer = read_at_most(&mut stdout, limit);
        // Also after a failure to read, or else the wait below could last forever.
        if !matches!(answer, Ok(Answer { cut: false, .. })) {
            child.kill().map_err(io_failed)?;
        }
        Ok((answer, super::joined(complaint)))
    })?;
    let status = child.wait().map_err(io_failed)?;
    let answer = answer.map_err(io_failed)?;
    let complaint = complaint.map_err(io_failed)?;

    if answer.cut || status.success() {
        return Ok(answer);
    }
    let complaint = String::from_utf8_lossy(&complaint).trim().to_owned();
    Err(failed(if complaint.is_empty() {
        status.to_string()
    } else {
        complaint
    }))
}

fn read_at_most(source: &mut impl io::Read, limit: u64) -> io::Result<Answer> {
    let mut bytes = Vec::new();
    source.by_ref().take(limit).read_to_end(&mut bytes)?;
    let mut next = [0];
    let cut = bytes.len() as u64 == limit && source.read(&mut next)? > 0;
    Ok(Answer { bytes, cut })
}

/// The only place in hiroen that starts a program.
fn start(directory: &Path, read: Read) -> Result<Child, GitError> {
    let mut git = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if is_dropped(&name) {
            git.env_remove(name);
        }
    }
    git.envs(VARIABLES);
    // These two run where hiroen was started. Every other read runs at the top of a work tree,
    // whose `.git` can be gone while the folder is still there. git would then answer for a
    // repository around it. A path with a colon cannot be named here, so there it still does.
    if !matches!(read, Read::Version | Read::TopLevel) {
        // git follows a link at the end of `directory` before it takes the `..`.
        git.env("GIT_CEILING_DIRECTORIES", directory.join(".."));
    }
    git.arg("-C")
        .arg(directory)
        .args(GLOBAL_OPTIONS)
        .args(read.arguments())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| GitError::Start(error.to_string()))
}

fn is_dropped(variable: &OsStr) -> bool {
    let name = variable.as_encoded_bytes();
    name.starts_with(b"GIT_")
        && !KEPT_VARIABLES
            .iter()
            .any(|kept| name.starts_with(kept.as_bytes()))
}
