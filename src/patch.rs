//! Unified diff text to [`Patch`], with the changed words of paired lines marked.

use crate::model::Patch;

/// Parses the output of `git diff` for one file.
pub fn parse(_diff: &[u8]) -> Patch {
    todo!()
}

/// An untracked file as a patch that adds every line.
pub fn of_new_file(_content: &[u8]) -> Patch {
    todo!()
}
