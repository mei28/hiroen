//! What differs from the last commit: the state of the branch and the changed files.

use std::{collections::HashSet, path::Path, thread};

use super::{
    GitError, ask,
    command::{Read, Since},
    joined,
    parse::{self, DiffEntry, Status, Tracked},
    untracked,
};
use crate::model::{ChangeKind, ChangedFile, Churn, RepoPath, Sha};

/// Tracked files first, then untracked.
pub(super) fn read(top_level: &Path) -> Result<(Status, Vec<ChangedFile>), GitError> {
    let (status, files) = thread::scope(|scope| {
        let status = scope.spawn(|| ask(top_level, Read::Status, parse::status));
        let files = files_since(top_level, Since::LastCommit);
        (joined(status), files)
    });
    let status = status?;
    let files = if status.unborn {
        // The other answer is only that HEAD does not resolve.
        let empty_tree = ask(top_level, Read::EmptyTree, parse::object_name)?;
        files_since(top_level, Since::EmptyTree(&empty_tree))
    } else {
        files
    }?;
    let changes = changes(top_level, files, &status)?;
    Ok((status, changes))
}

fn files_since(top_level: &Path, since: Since) -> Result<Vec<DiffEntry>, GitError> {
    ask(
        top_level,
        Read::WorkTreeFiles { since },
        parse::diff_entries,
    )
}

fn changes(
    top_level: &Path,
    files: Vec<DiffEntry>,
    status: &Status,
) -> Result<Vec<ChangedFile>, GitError> {
    let restored = restored_binaries(top_level, &files, status)?;
    let tracked = files.into_iter().filter_map(|file| {
        let state = status.tracked.get(&file.path).copied();
        // git diff lists a file whose times are not those in the index without a look at its
        // content. git status has looked, and so has the count of the lines.
        let same = file.unverified.is_some()
            && (state.is_none() || file.churn.is_none() || restored.contains(&file.path));
        let unmerged = state == Some(Tracked::Unmerged);
        (unmerged || !same).then(|| ChangedFile {
            path: file.path,
            old_path: file.old_path,
            kind: if unmerged {
                ChangeKind::Unmerged
            } else {
                file.kind
            },
            staged: matches!(state, Some(Tracked::Changed { index: true, .. })),
            churn: file.churn.unwrap_or(Churn::Lines {
                added: 0,
                removed: 0,
            }),
        })
    });
    let untracked = status
        .untracked
        .iter()
        .filter_map(|path| untracked::change(top_level, path));
    Ok(tracked.chain(untracked).collect())
}

/// The binary files that were staged and then became again what they were in the last commit.
/// git compares the disk with the index and the index with the commit, but does not say
/// whether the disk and the commit are the same.
fn restored_binaries(
    top_level: &Path,
    files: &[DiffEntry],
    status: &Status,
) -> Result<HashSet<RepoPath>, GitError> {
    let changed_twice = Tracked::Changed {
        index: true,
        disk: true,
    };
    let (paths, committed): (Vec<&RepoPath>, Vec<&Sha>) = files
        .iter()
        .filter(|file| file.churn == Some(Churn::Binary))
        .filter(|file| status.tracked.get(&file.path) == Some(&changed_twice))
        .filter_map(|file| Some((&file.path, file.unverified.as_ref()?)))
        .unzip();
    if paths.is_empty() {
        return Ok(HashSet::new());
    }
    let on_disk = ask(
        top_level,
        Read::ContentNames { paths: &paths },
        parse::object_names,
    )?;
    Ok(paths
        .into_iter()
        .zip(committed.into_iter().zip(&on_disk))
        .filter(|(_, (committed, on_disk))| committed == on_disk)
        .map(|(path, _)| path.clone())
        .collect())
}
