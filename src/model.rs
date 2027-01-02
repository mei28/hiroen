//! What hiroen knows about a repository. Every type here is a plain value: no I/O, no styling.

use std::{
    ffi::{OsStr, OsString},
    ops::{Range, RangeInclusive},
    path::PathBuf,
};

/// A path as git printed it, relative to the top of the work tree. The bytes are kept so that
/// a name that is not UTF-8 still reaches git unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoPath(OsString);

impl RepoPath {
    pub fn new(path: impl Into<OsString>) -> Self {
        Self(path.into())
    }

    pub fn as_os_str(&self) -> &OsStr {
        &self.0
    }

    /// For the screen and the clipboard. Bytes that are not UTF-8 become U+FFFD.
    pub fn display(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

/// A full object name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sha(String);

impl Sha {
    pub fn new(hex: impl Into<String>) -> Self {
        Self(hex.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Seconds since the Unix epoch, as git records them.
pub type Timestamp = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    TypeChanged,
    Unmerged,
    /// On disk, not ignored, and unknown to git.
    Untracked,
}

/// How much of a file changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Churn {
    Lines {
        added: u32,
        removed: u32,
    },
    Binary,
    /// An untracked file too large to count on every refresh.
    Large {
        bytes: u64,
    },
    /// An untracked directory that is a repository of its own.
    NestedRepository,
    /// An untracked file that could not be read, with the reason.
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: RepoPath,
    /// Where a renamed file came from.
    pub old_path: Option<RepoPath>,
    pub kind: ChangeKind,
    /// Some of the change is in the index. Always false for a file of a commit.
    pub staged: bool,
    pub churn: Churn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefLabel {
    Local(String),
    Remote(String),
    Tag(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: Sha,
    /// The abbreviation git chose, unique in this repository.
    pub short: String,
    /// Kept for the history graph that is planned; more than one marks a merge.
    pub parents: Vec<Sha>,
    pub author: String,
    pub time: Timestamp,
    pub refs: Vec<RefLabel>,
    pub subject: String,
    /// The message without its subject. Empty when there is none.
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitDetail {
    pub commit: Commit,
    /// Against the first parent, or against nothing for a root commit.
    pub files: Vec<ChangedFile>,
}

/// A commit that changed one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileCommit {
    pub commit: Commit,
    /// The name of the file in this commit.
    pub path: RepoPath,
    /// Where this commit renamed it from.
    pub old_path: Option<RepoPath>,
}

/// A function in the text of a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Function {
    pub name: String,
    /// From the line of its name to its last one, counted from 1.
    pub lines: RangeInclusive<u32>,
}

/// A function by the version of the file it was seen in. Other versions can have it on other lines,
/// or have another function of the same name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SeenFunction {
    /// What git calls the content of the file.
    pub version: Sha,
    pub function: Function,
}

/// A function as the last commit has it, and what led to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionDetail {
    pub tip: Sha,
    /// The name of the file in `tip`.
    pub path: RepoPath,
    pub function: Function,
    /// From the commit that added it to the last one that changed it, newest first.
    pub commits: Vec<FunctionCommit>,
}

/// A commit that changed a function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionCommit {
    pub commit: Commit,
    /// Its place among the commits that git lists for the lines, from 0. Some of those are about what
    /// was there before the function.
    pub nth: usize,
    /// The lines of the function after this commit, if git follows others with them.
    pub own_lines: Option<RangeInclusive<u32>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divergence {
    pub ahead: u32,
    pub behind: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    /// Also a branch without a commit yet: the overview then has no commits.
    Branch {
        name: String,
        upstream: Option<Divergence>,
    },
    Detached {
        short: String,
    },
}

/// Where a branch stands against the base branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Base,
    /// Its tip is an ancestor of the base. A squash merge does not show here.
    Merged,
    Diverged(Divergence),
    /// There is nothing to compare: the repository has no branch hiroen takes as the base, or
    /// the worktree has no commit yet.
    NoBase,
}

impl Standing {
    /// Of anything but the base itself. `divergence` is None when there is no base.
    pub fn from_divergence(divergence: Option<Divergence>) -> Self {
        match divergence {
            None => Self::NoBase,
            Some(Divergence { ahead: 0, .. }) => Self::Merged,
            Some(divergence) => Self::Diverged(divergence),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub tip: Sha,
    pub time: Timestamp,
    pub subject: String,
    /// Checked out in this work tree.
    pub current: bool,
    pub standing: Standing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchDetail {
    pub name: String,
    pub lineage: Lineage,
}

/// What led to a tip, seen from the base branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lineage {
    pub standing: Standing,
    /// The name of the base branch, when there is one.
    pub base: Option<String>,
    /// Only the commits missing from the base when the tip has diverged, otherwise its whole
    /// history.
    pub commits: Vec<Commit>,
    /// None unless the tip has diverged from a base it shares a commit with.
    pub since_base: Option<SinceBase>,
}

/// What changed from where a tip left the base up to the tip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinceBase {
    pub merge_base: Sha,
    pub tip: Sha,
    pub files: Vec<ChangedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// None when its HEAD is detached.
    pub branch: Option<String>,
    /// The one hiroen was opened in.
    pub current: bool,
    pub state: WorktreeState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorktreeState {
    Ready {
        changes: usize,
        /// Against the base branch.
        divergence: Option<Divergence>,
        /// Of its last commit. None before the first one.
        time: Option<Timestamp>,
    },
    /// git still lists it, but its directory is gone.
    Missing,
    /// git could not read it, with what git said.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeDetail {
    pub path: PathBuf,
    /// None when its HEAD is detached.
    pub branch: Option<String>,
    /// As in the overview, for the files of this worktree.
    pub changes: Vec<ChangedFile>,
    /// Of its last commit.
    pub lineage: Lineage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overview {
    /// The one hiroen was opened in. HEAD and the changes are those of this work tree.
    pub work_tree: PathBuf,
    pub head: Head,
    /// Everything that differs from the last commit, tracked files first, then untracked.
    pub changes: Vec<ChangedFile>,
    pub commit_total: usize,
    /// The newest commits, at most as many as the repository was told to list.
    pub recent: Vec<Commit>,
    /// The current branch first, then the most recent first.
    pub branches: Vec<Branch>,
    /// The current worktree first, then in git's order.
    pub worktrees: Vec<Worktree>,
}

/// What a search on the first screen looks through beside the overview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    /// Every file in the index, by path. One that is deleted on disk is still here.
    pub tracked: Vec<RepoPath>,
    /// All commits of the current HEAD, newest first.
    pub commits: Vec<Commit>,
}

/// How many commits the overview lists unless the configuration names another number.
pub const RECENT_COMMITS: usize = 8;

/// The two sides of a diff. A side on disk belongs to one work tree, by its top directory. A
/// commit belongs to the whole repository.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffRange {
    /// The last commit of a work tree against its files on disk.
    Uncommitted {
        work_tree: PathBuf,
    },
    /// Nothing against an untracked file on disk.
    Untracked {
        work_tree: PathBuf,
    },
    /// A commit against its first parent, or against nothing for a root commit.
    Commit(Sha),
    Between {
        old: Sha,
        new: Sha,
    },
    /// What `commit` did to one function. The path of the target and `lines` are those of `tip`.
    Function {
        tip: Sha,
        lines: RangeInclusive<u32>,
        commit: Sha,
        /// As in [`FunctionCommit`].
        nth: usize,
        /// As in [`FunctionCommit`].
        own_lines: Option<RangeInclusive<u32>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiffTarget {
    pub path: RepoPath,
    pub old_path: Option<RepoPath>,
    pub range: DiffRange,
}

/// A file by its name now and by the one in the last commit. They differ while a rename is not
/// committed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileName {
    pub path: RepoPath,
    pub committed_as: RepoPath,
}

/// What a person looks at when they ask for its history.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    /// The file, in the list or in the diff that shows it.
    pub target: DiffTarget,
    /// The selected line of the diff. None for the file as a whole.
    pub line: Option<DiffLine>,
    /// The file whose page the diff was opened from. The target can have an earlier name of it.
    pub page: Option<FileName>,
}

/// A line of a diff with all of its hunk, which tells whether a version of the file still has it there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiffLine {
    pub hunk: Hunk,
    /// The place of the line in the hunk.
    pub index: usize,
}

/// The page that has the history of an [`Origin`], with what it shows. So a person waits once, and
/// not for the way and then for the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Function {
        file: FileName,
        seen: SeenFunction,
        detail: FunctionDetail,
    },
    File {
        file: FileName,
        commits: Vec<FileCommit>,
        /// The function of the line, if the last commit does not have it.
        without: Option<String>,
    },
    /// The page of the file that the diff was opened from.
    Here { without: Option<String> },
    /// HEAD never had the file.
    Nowhere,
}

/// Everything a page can ask about the repository.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Query {
    Overview,
    Contents,
    /// All commits of the current HEAD.
    History,
    /// The commits of the current HEAD that changed one file, also under its earlier names.
    File {
        path: RepoPath,
        /// Its name in the last commit. Another one than `path` while a rename is not committed.
        committed_as: RepoPath,
    },
    /// The same commits, for a page that has nothing else.
    FileCommits {
        path: RepoPath,
        committed_as: RepoPath,
    },
    /// The functions of one file in the last commit.
    Functions {
        path: RepoPath,
        committed_as: RepoPath,
    },
    /// The commits of the current HEAD that changed one function.
    Function {
        path: RepoPath,
        committed_as: RepoPath,
        seen: SeenFunction,
    },
    Commit(Sha),
    /// A local branch, by name.
    Branch(String),
    /// A worktree, by its path in the overview.
    Worktree(PathBuf),
    Diff(DiffTarget),
    /// Which page has the history of this, and what it shows.
    HistoryOf(Box<Origin>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Overview(Overview),
    Contents(Contents),
    History(Vec<Commit>),
    /// To both questions about the commits of a file.
    File(Vec<FileCommit>),
    /// In the order of the file. Empty if hiroen finds none, or if the last commit has no such file.
    Functions(Vec<SeenFunction>),
    Function(FunctionDetail),
    Commit(CommitDetail),
    Branch(BranchDetail),
    Worktree(WorktreeDetail),
    Diff(Patch),
    HistoryOf(Destination),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Patch {
    pub hunks: Vec<Hunk>,
    /// What git says beside the lines: a mode change, a rename, a binary file.
    pub notes: Vec<String>,
    /// The patch was longer than hiroen reads, so the end is missing.
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Hunk {
    pub new_start: u32,
    /// What follows the second `@@`, usually the enclosing function.
    pub context: String,
    pub lines: Vec<PatchLine>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PatchLine {
    pub kind: LineKind,
    /// The line number on the old side. For an added line, the next old line.
    pub old: u32,
    /// The line number on the new side. For a removed line, the next new line, which is where
    /// `path:line` should lead.
    pub new: u32,
    /// Without the leading marker and the newline. Tabs are kept.
    pub text: String,
    /// Byte ranges of `text` that differ from the line it is paired with.
    pub emphasis: Vec<Range<usize>>,
}

/// What a stretch of source code is, independent of the color it gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Syntax {
    Comment,
    String,
    Constant,
    Keyword,
    Type,
    Function,
}

/// The colored stretches of one patch line, in order and not overlapping. Text outside them
/// is plain.
pub type SyntaxSpans = Vec<(Range<usize>, Syntax)>;
