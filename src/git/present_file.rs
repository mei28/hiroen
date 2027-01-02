//! What the last commit has of a file that was seen elsewhere: in an older commit, on another branch or
//! in another work tree.

use std::path::Path;

use super::{
    GitError, ask,
    command::Read,
    file::names_until,
    file_version::{FileVersion, entry_in},
    parse::{self, LoggedCommit, LoggedFile, Source},
    revision::Revision,
};
use crate::model::{FileName, RepoPath, Sha};

pub(super) struct PresentFile {
    pub(super) name: FileName,
    /// None if the last commit has no such file, or a link or a submodule in its place.
    pub(super) version: Option<FileVersion>,
}

impl PresentFile {
    /// Without a rename that is not committed.
    fn new(name: RepoPath, version: Option<FileVersion>) -> Self {
        Self {
            name: FileName {
                path: name.clone(),
                committed_as: name,
            },
            version,
        }
    }
}

/// The file that had this name in the commit `seen_in`. None if `tip` and the commits before it never
/// had it.
pub(super) fn search(
    top_level: &Path,
    tip: &Sha,
    name: &RepoPath,
    seen_in: Revision,
) -> Result<Option<PresentFile>, GitError> {
    let found = follow(top_level, tip, name)?;
    if found.is_some() {
        return Ok(found);
    }
    // Another branch can have renamed the file.
    let Some(commit) = seen_in.commit(top_level)? else {
        return Ok(None);
    };
    for earlier in &names_until(top_level, &commit, name)?[1..] {
        let found = follow(top_level, tip, earlier)?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// The file that `tip` has under this name or under one it got later, or else the last of these names.
/// None if no commit ever had the first one.
fn follow(top_level: &Path, tip: &Sha, name: &RepoPath) -> Result<Option<PresentFile>, GitError> {
    let mut name = name.clone();
    let mut left = Vec::new();
    loop {
        if let Some(entry) = entry_in(top_level, tip, &name)? {
            return Ok(Some(PresentFile::new(name, FileVersion::of(&entry))));
        }
        let Some(end) = end_of(top_level, tip, &name)? else {
            return Ok(None);
        };
        match end.new_name {
            // Two branches can have renamed the file in a circle.
            Some(new_name) if !left.contains(&new_name) => {
                left.push(name);
                name = new_name;
            }
            _ => return Ok(Some(PresentFile::new(name, None))),
        }
    }
}

/// What a commit did that took a name away.
struct End {
    /// None if it deleted the file.
    new_name: Option<RepoPath>,
    /// It is a merge that deleted the file. A file that the other branch renamed and then wrote anew looks
    /// like that too, and only a commit of that branch has the new name.
    is_doubtful: bool,
}

/// How `name` came to an end, which no file has in `tip`. None if none ever had it.
fn end_of(top_level: &Path, tip: &Sha, name: &RepoPath) -> Result<Option<End>, GitError> {
    let removals = |limit| {
        let removals = Read::Removals { tip, name, limit };
        ask(top_level, removals, parse::commits_with_names)
    };
    // This one tells it in most cases, and the others take as long again.
    let newest = removals(Some(1))?;
    if newest.is_empty() {
        return Ok(None);
    }
    match end_in(newest, name) {
        Some(end) if !end.is_doubtful => Ok(Some(end)),
        // It can also be about another file, in a folder that has this name now.
        _ => Ok(end_in(removals(None)?, name)),
    }
}

/// The newest one that is not doubtful, or else the newest one.
fn end_in(removals: Vec<LoggedCommit>, name: &RepoPath) -> Option<End> {
    let ends = removals
        .into_iter()
        .flat_map(|LoggedCommit { commit, files }| {
            let is_merge = commit.parents.len() > 1;
            let new_names = files.into_iter().filter_map(|file| taken_from(file, name));
            new_names.map(move |new_name| End {
                is_doubtful: is_merge && new_name.is_none(),
                new_name,
            })
        });
    ends.min_by_key(|end| end.is_doubtful)
}

/// The new name of the file if `name` was taken from it. That is none if it was deleted.
fn taken_from(removed: LoggedFile, name: &RepoPath) -> Option<Option<RepoPath>> {
    match removed.source {
        Some(Source::RenamedFrom(old)) => (old == *name).then_some(Some(removed.path)),
        Some(Source::CopiedFrom(_)) => None,
        None => (removed.path == *name).then_some(None),
    }
}
