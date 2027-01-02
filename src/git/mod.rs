//! Questions to git. [`Repository`] turns a [`Query`] into an [`Answer`]; [`command`] is the
//! only place in hiroen that starts a program.

mod changes;
pub mod command;
mod contents;
mod diff;
mod file;
mod file_version;
mod function_diff;
mod function_log;
mod functions;
mod history;
mod history_of;
mod overview;
mod parse;
mod past;
mod present_file;
mod refs;
mod revision;
mod seen_line;
mod untracked;
mod worktrees;

use std::{
    ffi::OsString,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::{self, ScopedJoinHandle},
};

use command::Read;
use functions::KnownFunctions;
use parse::Malformed;
use past::Past;
use worktrees::DetachedPositions;

use crate::model::{Answer, Query, RECENT_COMMITS, RepoPath};

/// The first version that never fetches a missing object when `GIT_NO_LAZY_FETCH` is set. 2.45.0
/// knows the variable, but `git show` and `git diff` still connect to the remote, and an older
/// one ignores it without a word. Everything else used here is older.
const OLDEST_GIT: Version = (2, 45, 1);

pub type Version = (u32, u32, u32);

/// git did not answer. The message is what git printed, ready for the screen.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GitError {
    #[error("cannot start git: {0}")]
    Start(String),
    #[error("git {command}: {message}")]
    Failed { command: String, message: String },
    #[error("git {} is too old: hiroen needs {} or newer", dotted(found), dotted(&OLDEST_GIT))]
    TooOld { found: Version },
    /// The branch was there when its name was read.
    #[error("branch {0} no longer exists")]
    NoSuchBranch(String),
    /// The function was there when its page was opened.
    #[error("function {name} no longer exists in {}", path.display())]
    NoSuchFunction { name: String, path: RepoPath },
    /// An untracked file, which hiroen reads itself.
    #[error("cannot read {}: {reason}", path.display())]
    Unreadable { path: RepoPath, reason: String },
    /// git answered in a form hiroen does not know.
    #[error("cannot read the output of git {command}: {detail}")]
    Unexpected { command: String, detail: String },
}

fn dotted((major, minor, patch): &Version) -> String {
    format!("{major}.{minor}.{patch}")
}

/// One work tree of a repository. Cheap to share between threads.
pub struct Repository {
    top_level: PathBuf,
    recent_commits: usize,
    past: Mutex<Option<Arc<Past>>>,
    detached: DetachedPositions,
    functions: KnownFunctions,
}

impl Repository {
    /// Finds the repository that holds `directory`. Fails outside a work tree and with a git
    /// older than hiroen needs.
    pub fn discover(directory: &Path) -> Result<Self, GitError> {
        let (version, top_level) = thread::scope(|scope| {
            let version = scope.spawn(|| ask(directory, Read::Version, parse::version));
            let top_level = command::run(directory, Read::TopLevel);
            (joined(version), top_level)
        });
        let found = version?;
        if found < OLDEST_GIT {
            return Err(GitError::TooOld { found });
        }
        let mut top_level = top_level?;
        top_level.pop_if(|last| *last == b'\n');
        Ok(Self {
            top_level: OsString::from_vec(top_level).into(),
            recent_commits: RECENT_COMMITS,
            past: Mutex::default(),
            detached: DetachedPositions::default(),
            functions: KnownFunctions::default(),
        })
    }

    /// Lists this many commits in the overview. At least one: a detached HEAD has its name from it.
    pub fn with_recent_commits(self, recent_commits: usize) -> Self {
        Self {
            recent_commits,
            ..self
        }
    }

    pub fn top_level(&self) -> &Path {
        &self.top_level
    }

    /// Blocks until git has answered.
    pub fn answer(&self, query: &Query) -> Result<Answer, GitError> {
        match query {
            Query::Overview => overview::read(self).map(Answer::Overview),
            Query::Contents => contents::read(&self.top_level).map(Answer::Contents),
            Query::History => history::of_head(&self.top_level).map(Answer::History),
            Query::File { path, committed_as } | Query::FileCommits { path, committed_as } => {
                file::history(&self.top_level, path, committed_as).map(Answer::File)
            }
            Query::Functions { path, committed_as } => {
                functions::of_file(self, path, committed_as).map(Answer::Functions)
            }
            Query::Function {
                path,
                committed_as,
                seen,
            } => functions::history(self, path, committed_as, seen).map(Answer::Function),
            Query::Commit(sha) => history::commit(&self.top_level, sha).map(Answer::Commit),
            Query::Branch(name) => history::branch(self, name).map(Answer::Branch),
            Query::Worktree(path) => worktrees::detail(self, path).map(Answer::Worktree),
            Query::Diff(target) => diff::read(self, target).map(Answer::Diff),
            Query::HistoryOf(origin) => history_of::find(self, origin).map(Answer::HistoryOf),
        }
    }

    /// Reads the past again only when HEAD, a branch or a tag is not where it was.
    fn past(&self) -> Result<Arc<Past>, GitError> {
        let refs = ask(&self.top_level, Read::Refs, parse::refs)?;
        if let Some(past) = lock(&self.past).as_ref().filter(|past| past.refs == refs) {
            return Ok(Arc::clone(past));
        }
        let past = Arc::new(Past::read(&self.top_level, refs, self.recent_commits)?);
        *lock(&self.past) = Some(Arc::clone(&past));
        Ok(past)
    }
}

fn ask<T>(
    directory: &Path,
    read: Read,
    parse: impl FnOnce(&[u8]) -> Result<T, Malformed>,
) -> Result<T, GitError> {
    parse(&command::run(directory, read)?).map_err(|Malformed(detail)| GitError::Unexpected {
        command: read.name(),
        detail,
    })
}

/// Waits for a thread. A panic in it goes on here.
fn joined<T>(thread: ScopedJoinHandle<'_, T>) -> T {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// A panic elsewhere leaves the value whole, since it is only ever replaced or added to.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
