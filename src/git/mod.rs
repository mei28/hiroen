//! Questions to git. [`Repository`] turns a [`Query`] into an [`Answer`]; [`command`] is the
//! only place in hiroen that starts a program.

mod changes;
pub mod command;
mod overview;
mod parse;
mod past;
mod refs;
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
use parse::Malformed;
use past::Past;
use worktrees::DetachedPositions;

use crate::model::{Answer, Query};

/// The first version with everything used here. Its release notes add `--no-lazy-fetch`, whose
/// variable `GIT_NO_LAZY_FETCH` an older git ignores without a word, and
/// `for-each-ref --include-root-refs`.
const OLDEST_GIT: (u32, u32) = (2, 45);

/// git did not answer. The message is what git printed, ready for the screen.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GitError {
    #[error("git を起動できません: {0}")]
    Start(String),
    #[error("git {command}: {message}")]
    Failed { command: String, message: String },
    #[error("git {}.{} では動きません。{}.{} 以降が必要です", found.0, found.1, OLDEST_GIT.0, OLDEST_GIT.1)]
    TooOld { found: (u32, u32) },
    /// git answered in a form hiroen does not know.
    #[error("git {command} の出力を読めません: {detail}")]
    Unexpected { command: String, detail: String },
}

/// One work tree of a repository. Cheap to share between threads.
pub struct Repository {
    top_level: PathBuf,
    past: Mutex<Option<Arc<Past>>>,
    detached: DetachedPositions,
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
            past: Mutex::default(),
            detached: DetachedPositions::default(),
        })
    }

    pub fn top_level(&self) -> &Path {
        &self.top_level
    }

    /// Blocks until git has answered.
    pub fn answer(&self, query: &Query) -> Result<Answer, GitError> {
        match query {
            Query::Overview => overview::read(self).map(Answer::Overview),
            _ => todo!(),
        }
    }

    /// Reads the past again only when HEAD, a branch or a tag is not where it was.
    fn past(&self) -> Result<Arc<Past>, GitError> {
        let refs = ask(&self.top_level, Read::Refs, parse::refs)?;
        if let Some(past) = lock(&self.past).as_ref().filter(|past| past.refs == refs) {
            return Ok(Arc::clone(past));
        }
        let past = Arc::new(Past::read(&self.top_level, refs)?);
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
