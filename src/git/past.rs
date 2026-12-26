//! What the commits say. Reading it takes as long as everything else together, and it stays the
//! same until a ref moves.

use std::{collections::HashMap, path::Path, thread};

use super::{GitError, ask, command::Read, joined, parse, refs::Ref, refs::Refs};
use crate::model::{Branch, Commit, Divergence, RECENT_COMMITS, Standing};

#[derive(Debug)]
pub(super) struct Past {
    pub(super) refs: Refs,
    pub(super) total: usize,
    pub(super) recent: Vec<Commit>,
    /// The full name of the base branch.
    base: Option<String>,
    /// Against the base branch, by the full name of the branch. Empty without a base.
    divergences: HashMap<String, Divergence>,
}

impl Past {
    pub(super) fn read(top_level: &Path, refs: Refs) -> Result<Self, GitError> {
        let (total, recent, divergences) = thread::scope(|scope| {
            let total = scope.spawn(|| match refs.head() {
                Some(head) => ask(
                    top_level,
                    Read::CommitCount { tip: &head.target },
                    parse::single_number,
                ),
                None => Ok(0),
            });
            let recent = scope.spawn(|| match refs.head() {
                Some(head) => commits(
                    top_level,
                    &refs,
                    Read::Log {
                        tip: &head.target,
                        without: None,
                        limit: Some(RECENT_COMMITS),
                    },
                ),
                None => Ok(Vec::new()),
            });
            let divergences = match refs.base() {
                Some(base) => ask(
                    top_level,
                    Read::Divergences { base: &base.target },
                    parse::divergences,
                ),
                None => Ok(HashMap::new()),
            };
            (joined(total), joined(recent), divergences)
        });
        Ok(Self {
            total: total?,
            recent: recent?,
            divergences: divergences?,
            base: refs.base().map(|base| base.name.clone()),
            refs,
        })
    }

    pub(super) fn divergence(&self, branch: &Ref) -> Option<Divergence> {
        self.divergences.get(&branch.name).copied()
    }

    /// The current branch first, then the most recent first.
    pub(super) fn branches(&self) -> Result<Vec<Branch>, GitError> {
        let mut branches = self
            .refs
            .branches()
            .map(|branch| self.branch(branch))
            .collect::<Result<Vec<_>, _>>()?;
        branches.sort_by_key(|branch| (!branch.current, std::cmp::Reverse(branch.time)));
        Ok(branches)
    }

    pub(super) fn branch(&self, found: &Ref) -> Result<Branch, GitError> {
        let time = found.time.ok_or_else(|| GitError::Unexpected {
            command: Read::Refs.name(),
            detail: format!("{} has no commit", found.name),
        })?;
        Ok(Branch {
            name: found.short_name().to_owned(),
            tip: found.target.clone(),
            time,
            subject: found.subject.clone(),
            current: self.refs.is_checked_out(found),
            standing: self.standing(found),
        })
    }

    fn standing(&self, branch: &Ref) -> Standing {
        if self.base.as_ref() == Some(&branch.name) {
            return Standing::Base;
        }
        match self.divergence(branch) {
            None => Standing::NoBase,
            Some(Divergence { ahead: 0, .. }) => Standing::Merged,
            Some(divergence) => Standing::Diverged(divergence),
        }
    }
}

/// Runs a [`Read::Log`] and labels its commits with their refs.
pub(super) fn commits(top_level: &Path, refs: &Refs, log: Read) -> Result<Vec<Commit>, GitError> {
    let mut commits = ask(top_level, log, parse::commits)?;
    refs.label(&mut commits);
    Ok(commits)
}
