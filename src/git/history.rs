//! Commits: the whole history, one commit, one branch.

use std::{path::Path, thread};

use super::{
    GitError, Repository, ask,
    command::Read,
    joined,
    parse::{self, DiffEntry},
    past::{Past, commits},
};
use crate::model::{
    BranchDetail, ChangedFile, Commit, CommitDetail, Lineage, Sha, SinceBase, Standing,
};

/// Every commit of HEAD. Empty before the first one.
pub(super) fn of_head(top_level: &Path) -> Result<Vec<Commit>, GitError> {
    let (refs, commits) = thread::scope(|scope| {
        let refs = scope.spawn(|| ask(top_level, Read::Refs, parse::refs));
        let commits = ask(top_level, Read::HeadLog, parse::commits);
        (joined(refs), commits)
    });
    let refs = refs?;
    if refs.head().is_none() {
        // The other answer is only that HEAD does not resolve.
        return Ok(Vec::new());
    }
    let mut commits = commits?;
    refs.label(&mut commits);
    Ok(commits)
}

fn whole(tip: &Sha) -> Read<'_> {
    Read::Log {
        tip,
        without: None,
        limit: None,
    }
}

pub(super) fn commit(top_level: &Path, sha: &Sha) -> Result<CommitDetail, GitError> {
    let (refs, detail) = thread::scope(|scope| {
        let refs = scope.spawn(|| ask(top_level, Read::Refs, parse::refs));
        let detail = ask(top_level, Read::Commit(sha), parse::commit_with_files);
        (joined(refs), detail)
    });
    let (mut commit, files) = detail?;
    refs?.label(std::slice::from_mut(&mut commit));
    Ok(CommitDetail {
        commit,
        files: changed_files(files),
    })
}

fn changed_files(entries: Vec<DiffEntry>) -> Vec<ChangedFile> {
    entries.into_iter().map(DiffEntry::into_change).collect()
}

pub(super) fn branch(repository: &Repository, name: &str) -> Result<BranchDetail, GitError> {
    let past = repository.past()?;
    let found = past
        .refs
        .branch(name)
        .ok_or_else(|| GitError::NoSuchBranch(name.to_owned()))?;
    let branch = past.branch(found)?;
    Ok(BranchDetail {
        lineage: lineage(repository.top_level(), &past, &branch.tip, branch.standing)?,
        name: branch.name,
    })
}

/// `standing` is where `tip` stands against the base.
pub(super) fn lineage(
    top_level: &Path,
    past: &Past,
    tip: &Sha,
    standing: Standing,
) -> Result<Lineage, GitError> {
    let base = past.refs.base();
    let base_name = base.map(|base| base.short_name().to_owned());

    let (Standing::Diverged(_), Some(base)) = (standing, base) else {
        return Ok(Lineage {
            standing,
            base: base_name,
            commits: commits(top_level, &past.refs, whole(tip))?,
            since_base: None,
        });
    };
    let only_here = Read::Log {
        tip,
        without: Some(&base.target),
        limit: None,
    };
    let (commits, since_base) = thread::scope(|scope| {
        let commits = scope.spawn(|| commits(top_level, &past.refs, only_here));
        let since_base = since_base(top_level, &base.target, tip);
        (joined(commits), since_base)
    });
    let since_base = since_base?;
    Ok(Lineage {
        standing,
        base: base_name,
        commits: commits?,
        since_base,
    })
}

/// None when the two share no commit.
fn since_base(top_level: &Path, base: &Sha, tip: &Sha) -> Result<Option<SinceBase>, GitError> {
    let merge_base = ask(top_level, Read::MergeBases(base, tip), parse::merge_base)?;
    let Some(merge_base) = merge_base else {
        return Ok(None);
    };
    let files = ask(
        top_level,
        Read::FilesBetween {
            old: &merge_base,
            new: tip,
        },
        parse::diff_entries,
    )?;
    Ok(Some(SinceBase {
        merge_base,
        tip: tip.clone(),
        files: changed_files(files),
    }))
}
