//! The commits of one file, past its renames.

use std::{path::Path, thread};

use super::{
    GitError, ask,
    command::Read,
    joined,
    parse::{self, LoggedCommit, Source},
    refs::Refs,
};
use crate::model::{FileCommit, RepoPath, Sha};

/// Newest first. Empty before the first commit of the file or of the repository.
///
/// `committed_as` is the name in the last commit, as long as a rename to `path` is not committed.
pub(super) fn history(
    top_level: &Path,
    path: &RepoPath,
    committed_as: &RepoPath,
) -> Result<Vec<FileCommit>, GitError> {
    let refs = ask(top_level, Read::Refs, parse::refs)?;
    history_by(top_level, &refs, path, committed_as)
}

/// The same for refs that were read before.
pub(super) fn history_by(
    top_level: &Path,
    refs: &Refs,
    path: &RepoPath,
    committed_as: &RepoPath,
) -> Result<Vec<FileCommit>, GitError> {
    let Some(head) = refs.head() else {
        return Ok(Vec::new());
    };
    let tip = &head.target;
    let of = |path| {
        let log = Read::FileLog { tip, path };
        let log = ask(top_level, log, parse::commits_with_names)?;
        Ok(without_other_files(log, path))
    };
    let mut history = if path == committed_as {
        of(path)?
    } else {
        let (new, old) = thread::scope(|scope| {
            let new = scope.spawn(|| of(path));
            let old = of(committed_as);
            (joined(new), old)
        });
        let (new, old) = (new?, old?);
        // The page keeps both names while it is open, and the rename may be committed by now.
        let mut old_paths = new.iter().filter_map(|found| found.old_path.as_ref());
        let is_committed = old_paths.any(|old_path| old_path == committed_as);
        if is_committed { new } else { old }
    };
    refs.label(history.iter_mut().map(|found| &mut found.commit));
    Ok(history)
}

/// What `git log --follow` says about the file that is called `path` now, and nothing else.
///
/// git goes on into the file that this one was copied from, and takes any empty file for a copy of
/// another one. Here the file starts with the copy. If its name was that of a folder before, git
/// also lists the commits of every file in there.
fn without_other_files(log: Vec<LoggedCommit>, path: &RepoPath) -> Vec<FileCommit> {
    let names = names(&log, path);
    let mut history = Vec::new();
    for LoggedCommit { commit, files } in log {
        let mut files = files.into_iter();
        let Some(file) = files.find(|file| names.contains(&file.path)) else {
            continue;
        };
        let is_copy = matches!(file.source, Some(Source::CopiedFrom(_)));
        history.push(FileCommit {
            commit,
            path: file.path,
            old_path: match file.source {
                Some(Source::RenamedFrom(path)) => Some(path),
                Some(Source::CopiedFrom(_)) | None => None,
            },
        });
        if is_copy {
            break;
        }
    }
    history
}

/// Every name the file has had on the way to `tip`, the last one first.
pub(super) fn names_until(
    top_level: &Path,
    tip: &Sha,
    path: &RepoPath,
) -> Result<Vec<RepoPath>, GitError> {
    let log = ask(
        top_level,
        Read::FileLog { tip, path },
        parse::commits_with_names,
    )?;
    Ok(names(&log, path))
}

/// Every name the file has had, the last one first. They have to be known before the first commit is
/// looked at: an edit under the old name comes before the rename if it was made later, on a branch
/// beside it.
fn names(log: &[LoggedCommit], path: &RepoPath) -> Vec<RepoPath> {
    let mut names = vec![path.clone()];
    for file in log.iter().flat_map(|logged| &logged.files) {
        if let Some(Source::RenamedFrom(old)) = &file.source
            && names.contains(&file.path)
            && !names.contains(old)
        {
            names.push(old.clone());
        }
    }
    names
}
