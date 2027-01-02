//! What a file is in a commit.

use std::path::Path;

use super::{
    GitError, ask,
    command::{self, Read},
    diff,
    parse::{self, EntryKind, TreeEntry},
};
use crate::model::{RepoPath, Sha};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct FileVersion {
    pub(super) path: RepoPath,
    /// The object name of its content.
    pub(super) version: Sha,
}

impl FileVersion {
    /// A folder, a symbolic link and a submodule are none.
    fn of(entry: &TreeEntry) -> Option<Self> {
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

/// The end of an enormous file is cut. No function is looked for in one that long.
pub(super) fn content(top_level: &Path, version: &Sha) -> Result<Vec<u8>, GitError> {
    let answer = command::run_at_most(top_level, Read::FileContent(version), diff::MAX_BYTES)?;
    Ok(answer.bytes)
}
