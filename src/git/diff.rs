//! The patch of one file.

use std::{path::Path, thread};

use super::{
    GitError, ask,
    command::{self, Read, Since},
    joined, parse, untracked,
};
use crate::{
    model::{DiffRange, DiffTarget, Patch, RepoPath},
    patch,
};

/// The end of a longer patch is cut. Nobody reads that far, and it would have to be kept in
/// memory.
pub(super) const MAX_BYTES: u64 = 8 << 20;

pub(super) fn read(top_level: &Path, target: &DiffTarget) -> Result<Patch, GitError> {
    // git finds a rename only when it sees both paths.
    let paths: Vec<&RepoPath> = target.old_path.iter().chain([&target.path]).collect();
    let paths = paths.as_slice();
    match &target.range {
        DiffRange::Uncommitted => since_last_commit(top_level, paths),
        DiffRange::Untracked => untracked::patch(top_level, &target.path),
        DiffRange::Commit(commit) => patch(top_level, Read::CommitPatch { commit, paths }),
        DiffRange::Between { old, new } => patch(top_level, Read::PatchBetween { old, new, paths }),
    }
}

fn since_last_commit(top_level: &Path, paths: &[&RepoPath]) -> Result<Patch, GitError> {
    let since = |since| patch(top_level, Read::WorkTreePatch { since, paths });
    let (head, patch) = thread::scope(|scope| {
        let head = scope.spawn(|| ask(top_level, Read::Head, parse::refs));
        let patch = since(Since::LastCommit);
        (joined(head), patch)
    });
    if head?.head().is_some() {
        return patch;
    }
    // The other answer is only that HEAD does not resolve.
    let empty_tree = ask(top_level, Read::EmptyTree, parse::object_name)?;
    since(Since::EmptyTree(&empty_tree))
}

fn patch(top_level: &Path, read: Read) -> Result<Patch, GitError> {
    let answer = command::run_at_most(top_level, read, MAX_BYTES)?;
    Ok(if answer.cut {
        Patch {
            truncated: true,
            ..patch::parse(whole_lines(&answer.bytes))
        }
    } else {
        patch::parse(&answer.bytes)
    })
}

/// `content` up to its last newline.
pub(super) fn whole_lines(content: &[u8]) -> &[u8] {
    let end = content.iter().rposition(|&byte| byte == b'\n');
    &content[..end.map_or(0, |end| end + 1)]
}
