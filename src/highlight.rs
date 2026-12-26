//! Syntax highlighting of a patch.

use crate::model::{Patch, RepoPath, SyntaxSpans};

/// Highlights `patch` hunk by hunk, top to bottom. `emit` gets the index of the first line of
/// each batch, counted over all hunks, and stops the work by returning false. Emits nothing
/// when the file's language is unknown.
pub fn highlight(
    _path: &RepoPath,
    _patch: &Patch,
    _emit: &mut dyn FnMut(usize, Vec<SyntaxSpans>) -> bool,
) {
    todo!()
}
