//! What a file is in a commit.

use std::path::Path;

use super::{
    GitError, ask,
    command::{self, Read},
    diff, parse,
};
use crate::model::{RepoPath, Sha};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct FileVersion {
    pub(super) path: RepoPath,
    /// The object name of its content.
    pub(super) version: Sha,
}

/// The file that has the first of these names in `commit`, if one has.
pub(super) fn version_in(
    top_level: &Path,
    commit: &Sha,
    names: &[&RepoPath],
) -> Result<Option<FileVersion>, GitError> {
    let entries = Read::TreeEntries {
        commit,
        paths: names,
    };
    let files = ask(top_level, entries, parse::tree_files)?;
    Ok(names.iter().find_map(|name| {
        // git also lists what is in a folder if the name ends with a slash.
        let (path, version) = files.iter().find(|(path, _)| path == *name)?;
        Some(FileVersion {
            path: path.clone(),
            version: version.clone(),
        })
    }))
}

/// The end of an enormous file is cut. No function is looked for in one that long.
pub(super) fn content(top_level: &Path, version: &Sha) -> Result<Vec<u8>, GitError> {
    let answer = command::run_at_most(top_level, Read::FileContent(version), diff::MAX_BYTES)?;
    Ok(answer.bytes)
}
