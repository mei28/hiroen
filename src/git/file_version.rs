//! What a file is in a commit or on disk.

use std::{fs, io::ErrorKind, path::Path};

use super::{
    GitError, ask,
    command::{self, Read},
    diff,
    parse::{self, EntryKind, TreeEntry},
};
use crate::{
    functions,
    model::{RepoPath, Sha},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct FileVersion {
    pub(super) path: RepoPath,
    /// The object name of its content.
    pub(super) version: Sha,
}

impl FileVersion {
    /// A folder, a symbolic link and a submodule are none.
    pub(super) fn of(entry: &TreeEntry) -> Option<Self> {
        (entry.kind == EntryKind::File).then(|| Self {
            path: entry.path.clone(),
            version: entry.object.clone(),
        })
    }
}

/// The file that has the first of these names in `commit`, if one has.
pub(super) fn version_in(
    top_level: &Path,
    commit: &Sha,
    names: &[&RepoPath],
) -> Result<Option<FileVersion>, GitError> {
    let entries = entries(top_level, commit, names)?;
    Ok(names.iter().find_map(|name| {
        let mut named = entries.iter().filter(|entry| entry.path == **name);
        named.find_map(FileVersion::of)
    }))
}

/// What has this name in `commit`, if that is no folder.
pub(super) fn entry_in(
    top_level: &Path,
    commit: &Sha,
    name: &RepoPath,
) -> Result<Option<TreeEntry>, GitError> {
    let mut entries = entries(top_level, commit, &[name])?.into_iter();
    Ok(entries.find(|entry| entry.path == *name && entry.kind != EntryKind::Folder))
}

/// git also lists what is in a folder if the name ends with a slash.
fn entries(
    top_level: &Path,
    commit: &Sha,
    names: &[&RepoPath],
) -> Result<Vec<TreeEntry>, GitError> {
    let paths = names;
    let entries = Read::TreeEntries { commit, paths };
    ask(top_level, entries, parse::tree_entries)
}

/// The content of a file of a work tree. None where no function is looked for: in a link, a folder or a
/// very long file, and where nothing is.
pub(super) fn on_disk(work_tree: &Path, path: &RepoPath) -> Result<Option<Vec<u8>>, GitError> {
    let place = work_tree.join(path.as_os_str());
    let read = || {
        let metadata = fs::symlink_metadata(&place)?;
        let is_searched = metadata.is_file() && metadata.len() <= functions::MAX_BYTES as u64;
        is_searched.then(|| fs::read(&place)).transpose()
    };
    match read() {
        // The second is for a folder on the way that is a file now.
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        content => content.map_err(|error| GitError::Unreadable {
            path: path.clone(),
            reason: error.to_string(),
        }),
    }
}

/// The end of an enormous file is cut. No function is looked for in one that long.
pub(super) fn content(top_level: &Path, version: &Sha) -> Result<Vec<u8>, GitError> {
    let answer = command::run_at_most(top_level, Read::FileContent(version), diff::MAX_BYTES)?;
    Ok(answer.bytes)
}
