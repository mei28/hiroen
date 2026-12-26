//! Questions to git. [`Repository`] turns a [`Query`] into an [`Answer`]; [`command`] is the
//! only place in hiroen that starts a program.

pub mod command;
mod parse;

use std::path::{Path, PathBuf};

use crate::model::{Answer, Query};

/// git did not answer. The message is what git printed, ready for the screen.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GitError {
    #[error("git を起動できません: {0}")]
    Start(String),
    #[error("git {command}: {message}")]
    Failed { command: String, message: String },
    /// git answered in a form hiroen does not know.
    #[error("git {command} の出力を読めません: {detail}")]
    Unexpected { command: String, detail: String },
}

/// One work tree of a repository. Cheap to share between threads.
pub struct Repository {
    top_level: PathBuf,
}

impl Repository {
    /// Finds the repository that holds `directory`. Fails outside a work tree and with a git
    /// older than hiroen needs.
    pub fn discover(_directory: &Path) -> Result<Self, GitError> {
        todo!()
    }

    pub fn top_level(&self) -> &Path {
        &self.top_level
    }

    /// Blocks until git has answered.
    pub fn answer(&self, _query: &Query) -> Result<Answer, GitError> {
        todo!()
    }
}
