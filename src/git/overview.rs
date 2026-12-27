//! The first page: everything about the repository at a glance.

use std::thread;

use super::{
    GitError, Repository, changes, command::Read, joined, parse::Status, past::Past, worktrees,
};
use crate::model::{Head, Overview};

pub(super) fn read(repository: &Repository) -> Result<Overview, GitError> {
    let top_level = repository.top_level();
    let (current, past, found) = thread::scope(|scope| {
        let current = scope.spawn(|| changes::read(top_level));
        let past = scope.spawn(|| repository.past());
        let found = worktrees::find(top_level);
        (joined(current), joined(past), found)
    });
    let (status, changes) = current?;
    let past = past?;
    let worktrees = worktrees::describe(
        top_level,
        found?,
        changes.len(),
        &past,
        &repository.detached,
    );
    Ok(Overview {
        work_tree: top_level.to_owned(),
        head: head(status, &past)?,
        changes,
        commit_total: past.total,
        recent: past.recent.clone(),
        branches: past.branches()?,
        worktrees,
    })
}

fn head(status: Status, past: &Past) -> Result<Head, GitError> {
    match (status.branch, past.recent.first()) {
        (Some(name), _) => Ok(Head::Branch {
            name,
            upstream: status.upstream,
        }),
        (None, Some(commit)) => Ok(Head::Detached {
            short: commit.short.clone(),
        }),
        (None, None) => Err(GitError::Unexpected {
            command: Read::Status.name(),
            detail: "a detached HEAD without a commit".to_owned(),
        }),
    }
}
