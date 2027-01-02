//! Commits that a diff is about without their names.

use std::path::Path;

use super::{GitError, ask, command::Read, parse};
use crate::model::Sha;

#[derive(Clone, Copy)]
pub(super) enum Revision<'a> {
    Commit(&'a Sha),
    FirstParentOf(&'a Sha),
    /// The last commit of a work tree.
    LastOf(&'a Path),
}

impl Revision<'_> {
    /// None if there is no such commit.
    pub(super) fn commit(self, top_level: &Path) -> Result<Option<Sha>, GitError> {
        match self {
            Self::Commit(commit) => Ok(Some(commit.clone())),
            Self::FirstParentOf(commit) => {
                let alone = Read::Log {
                    tip: commit,
                    without: None,
                    limit: Some(1),
                };
                let commits = ask(top_level, alone, parse::commits)?;
                let mut parents = commits.into_iter().flat_map(|commit| commit.parents);
                Ok(parents.next())
            }
            Self::LastOf(work_tree) => {
                let refs = ask(work_tree, Read::Head, parse::refs)?;
                Ok(refs.head().map(|head| head.target.clone()))
            }
        }
    }
}
