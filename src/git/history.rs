//! Commits: the whole history, one commit, one branch.

use std::{path::Path, thread};

use super::{
    GitError, Repository, ask,
    command::Read,
    joined,
    parse::{self, DiffEntry},
    past::commits,
};
use crate::model::{BranchDetail, ChangedFile, Commit, CommitDetail, Sha, Standing};

/// Every commit of HEAD. Empty before the first one.
pub(super) fn of_head(top_level: &Path) -> Result<Vec<Commit>, GitError> {
    let refs = ask(top_level, Read::Refs, parse::refs)?;
    match refs.head() {
        Some(head) => commits(top_level, &refs, whole(&head.target)),
        None => Ok(Vec::new()),
    }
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
    let (mut commit, body, files) = detail?;
    refs?.label(std::slice::from_mut(&mut commit));
    Ok(CommitDetail {
        commit,
        body,
        files: changed_files(files),
    })
}

fn changed_files(entries: Vec<DiffEntry>) -> Vec<ChangedFile> {
    entries.into_iter().map(DiffEntry::into_change).collect()
}

pub(super) fn branch(repository: &Repository, name: &str) -> Result<BranchDetail, GitError> {
    let top_level = repository.top_level();
    let past = repository.past()?;
    let found = past
        .refs
        .branch(name)
        .ok_or_else(|| GitError::NoSuchBranch(name.to_owned()))?;
    let branch = past.branch(found)?;
    let base = past.refs.base();
    let base_name = base.map(|base| base.short_name().to_owned());
    let tip = &found.target;

    let (Standing::Diverged(_), Some(base)) = (branch.standing, base) else {
        return Ok(BranchDetail {
            commits: commits(top_level, &past.refs, whole(tip))?,
            branch,
            base: base_name,
            files: Vec::new(),
            merge_base: None,
        });
    };
    let only_here = Read::Log {
        tip,
        without: Some(&base.target),
        limit: None,
    };
    let (commits, since_base) = thread::scope(|scope| {
        let commits = scope.spawn(|| commits(top_level, &past.refs, only_here));
        let since_base = files_since_merge_base(top_level, &base.target, tip);
        (joined(commits), since_base)
    });
    let (merge_base, files) = since_base?;
    Ok(BranchDetail {
        commits: commits?,
        branch,
        base: base_name,
        files,
        merge_base,
    })
}

/// No merge base and no files when the two share no commit.
fn files_since_merge_base(
    top_level: &Path,
    base: &Sha,
    tip: &Sha,
) -> Result<(Option<Sha>, Vec<ChangedFile>), GitError> {
    let merge_base = ask(top_level, Read::MergeBases(base, tip), parse::merge_base)?;
    let files = match &merge_base {
        Some(old) => ask(
            top_level,
            Read::FilesBetween { old, new: tip },
            parse::diff_entries,
        )?,
        None => Vec::new(),
    };
    Ok((merge_base, changed_files(files)))
}
