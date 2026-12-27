//! The work trees of the repository, each with its own changes.

use std::{collections::HashMap, path::Path, sync::Mutex, thread};

use super::{
    GitError, Repository, ask, changes,
    command::Read,
    history, joined, lock,
    parse::{self, ListedWorktree, Status},
    past::Past,
};
use crate::model::{
    Divergence, Lineage, Sha, Standing, Timestamp, Worktree, WorktreeDetail, WorktreeState,
};

pub(super) struct Found {
    listed: ListedWorktree,
    contents: Contents,
}

enum Contents {
    /// The one hiroen was opened in. Its changes are read for a page of their own.
    Current,
    Changed(usize),
    Missing,
    Failed(String),
}

/// The current worktree first, then in git's order.
pub(super) fn find(top_level: &Path) -> Result<Vec<Found>, GitError> {
    let mut listed = ask(top_level, Read::Worktrees, parse::worktrees)?;
    let mut current = listed.iter().position(|tree| tree.path == top_level);
    if current.is_none() && is_main(top_level)? {
        // git takes the main worktree to be beside its `.git`. For a submodule, or with
        // `init --separate-git-dir`, it names the git directory instead.
        if let Some(main) = listed.first_mut() {
            main.path = top_level.to_owned();
            current = Some(0);
        }
    }
    if let Some(current) = current {
        listed[..=current].rotate_right(1);
    }
    let listed = listed.into_iter().filter(|tree| !tree.bare);
    Ok(thread::scope(|scope| {
        let found: Vec<_> = listed
            .map(|listed| {
                scope.spawn(move || Found {
                    contents: contents(top_level, &listed),
                    listed,
                })
            })
            .collect();
        found.into_iter().map(joined).collect()
    }))
}

/// Whether this is the main worktree and not one that `git worktree add` made.
fn is_main(top_level: &Path) -> Result<bool, GitError> {
    ask(top_level, Read::GitDirectories, parse::is_twice_the_same)
}

fn contents(top_level: &Path, worktree: &ListedWorktree) -> Contents {
    if worktree.path == top_level {
        return Contents::Current;
    }
    match worktree.path.try_exists() {
        Ok(true) if !worktree.prunable => {}
        Ok(_) => return Contents::Missing,
        Err(error) => return Contents::Failed(error.to_string()),
    }
    match ask(&worktree.path, Read::Status, parse::status) {
        Ok(status) => Contents::Changed(status.changes),
        Err(error) => Contents::Failed(error.to_string()),
    }
}

/// Against the base branch, and the time of the last commit. Neither exists before the first
/// commit.
type Position = (Option<Divergence>, Option<Timestamp>);

/// Where the commits of detached worktrees stand, by base and by commit. Two commits never
/// change, so what is known stays true.
#[derive(Default)]
pub(super) struct DetachedPositions(Mutex<HashMap<(Option<Sha>, Sha), Position>>);

pub(super) fn describe(
    top_level: &Path,
    found: Vec<Found>,
    current_changes: usize,
    past: &Past,
    detached: &DetachedPositions,
) -> Vec<Worktree> {
    let describe = |Found { listed, contents }| {
        let ready = |changes| match position(top_level, past, detached, &listed) {
            Ok((divergence, time)) => WorktreeState::Ready {
                changes,
                divergence,
                time,
            },
            Err(error) => WorktreeState::Failed(error.to_string()),
        };
        Worktree {
            current: matches!(contents, Contents::Current),
            state: match contents {
                Contents::Current => ready(current_changes),
                Contents::Changed(changes) => ready(changes),
                Contents::Missing => WorktreeState::Missing,
                Contents::Failed(reason) => WorktreeState::Failed(reason),
            },
            path: listed.path,
            branch: listed.branch,
        }
    };
    found.into_iter().map(describe).collect()
}

fn position(
    top_level: &Path,
    past: &Past,
    detached: &DetachedPositions,
    worktree: &ListedWorktree,
) -> Result<Position, GitError> {
    let Some(head) = &worktree.head else {
        return Ok((None, None));
    };
    let branch = worktree
        .branch
        .as_ref()
        .and_then(|name| past.refs.branch(name));
    match branch {
        Some(branch) => Ok((past.divergence(branch), branch.time)),
        None => detached.position(top_level, past, head),
    }
}

impl DetachedPositions {
    fn position(&self, top_level: &Path, past: &Past, head: &Sha) -> Result<Position, GitError> {
        let base = past.refs.base().map(|base| &base.target);
        let key = (base.cloned(), head.clone());
        if let Some(position) = lock(&self.0).get(&key) {
            return Ok(*position);
        }
        let time = Read::CommitTime { commit: head };
        let time = ask(top_level, time, parse::single_number)?;
        let divergence = base
            .map(|base| {
                ask(
                    top_level,
                    Read::Divergence { base, tip: head },
                    parse::divergence,
                )
            })
            .transpose()?;
        let position = (divergence, Some(time));
        lock(&self.0).insert(key, position);
        Ok(position)
    }
}

/// One worktree with its changes and what led to its last commit.
pub(super) fn detail(repository: &Repository, path: &Path) -> Result<WorktreeDetail, GitError> {
    let (current, past) = thread::scope(|scope| {
        let past = scope.spawn(|| repository.past());
        (changes::read(path), joined(past))
    });
    let (status, changes) = current?;
    let past = past?;
    Ok(WorktreeDetail {
        path: path.to_owned(),
        lineage: lineage(repository, &past, &status)?,
        branch: status.branch,
        changes,
    })
}

/// Of its branch, as on the page of that branch, or of HEAD when it is detached.
fn lineage(repository: &Repository, past: &Past, status: &Status) -> Result<Lineage, GitError> {
    let top_level = repository.top_level();
    let branch = status.branch.as_ref();
    let branch = branch.and_then(|name| past.refs.branch(name));
    let (tip, standing) = match (branch, &status.head) {
        (Some(branch), _) => (&branch.target, past.standing(branch)),
        (None, Some(head)) => {
            let (divergence, _) = repository.detached.position(top_level, past, head)?;
            (head, Standing::from_divergence(divergence))
        }
        (None, None) => {
            let base = past.refs.base();
            return Ok(Lineage {
                standing: Standing::NoBase,
                base: base.map(|base| base.short_name().to_owned()),
                commits: Vec::new(),
                since_base: None,
            });
        }
    };
    history::lineage(top_level, past, tip, standing)
}
